//! Capability-based local host. The embedding process keeps the administrative handle.
use super::*;
use std::sync::{Mutex, RwLock};
use uuid::Uuid;
struct Grant {
    dataset: String,
    budget: usize,
    user: String,
}
struct Shared {
    root: PathBuf,
    _guard: Store,
    head: RwLock<Arc<Head>>,
    grants: RwLock<BTreeMap<Uuid, Grant>>,
    audit: Mutex<File>,
    writer: Mutex<()>,
}
pub struct Server(Arc<Shared>);
#[derive(Clone)]
pub struct Client {
    state: Arc<Shared>,
    key: Uuid,
}
pub struct Cursor {
    version: u64,
    key: Uuid,
    rows: std::vec::IntoIter<Value>,
}
fn lock_error<T>(_: T) -> anyhow::Error {
    anyhow::anyhow!("REOPEN_REQUIRED")
}
impl Server {
    pub fn open(root: &Path) -> Result<Self> {
        let (guard, _) = Store::open_mode(root, Role::Admin, true)?;
        ensure!(!guard.degraded && !guard.check_manifest()?, "READ_ONLY");
        let audit = File::options()
            .create(true)
            .append(true)
            .open(root.join("series.audit"))?;
        Ok(Self(Arc::new(Shared {
            root: root.canonicalize()?,
            _guard: guard,
            head: RwLock::new(Arc::new(current(root)?)),
            grants: RwLock::new(BTreeMap::new()),
            audit: Mutex::new(audit),
            writer: Mutex::new(()),
        })))
    }
    pub fn issue(&self, user: &str, dataset: &str, budget: usize) -> Result<Uuid> {
        ensure!(
            valid(user) && valid(dataset) && (1..=50_000_000).contains(&budget),
            "INVALID_GRANT"
        );
        let id = Uuid::new_v4();
        self.0.grants.write().map_err(lock_error)?.insert(
            id,
            Grant {
                dataset: dataset.into(),
                budget,
                user: user.into(),
            },
        );
        Ok(id)
    }
    pub fn connect(&self, key: Uuid) -> Result<Client> {
        ensure!(
            self.0.grants.read().map_err(lock_error)?.contains_key(&key),
            "ACCESS_DENIED"
        );
        Ok(Client {
            state: self.0.clone(),
            key,
        })
    }
    pub fn revoke(&self, key: Uuid) -> Result<()> {
        self.0.grants.write().map_err(lock_error)?.remove(&key);
        Ok(())
    }
    pub fn rebuild(&self, compact: bool) -> Result<()> {
        let _writer = self.0.writer.lock().map_err(lock_error)?;
        let root = &self.0.root;
        rebuild(root, current(root)?, compact)?;
        *self.0.head.write().map_err(lock_error)? = Arc::new(current(root)?);
        Ok(())
    }
}
impl Client {
    fn access<T>(&self, action: &str, f: impl FnOnce(&Grant, &Head) -> Result<T>) -> Result<T> {
        let grants = self.state.grants.read().map_err(lock_error)?;
        let head = self.state.head.read().map_err(lock_error)?.clone();
        let g = grants.get(&self.key);
        let result = g.context("ACCESS_DENIED").and_then(|grant| f(grant, &head));
        let mut log = self.state.audit.lock().map_err(lock_error)?;
        writeln!(
            log,
            "{}",
            json!({"time":chrono::Utc::now(),"user":g.map(|x|&x.user),"dataset":g.map(|x|&x.dataset),"operation":action,"version":head.version,"ok":result.is_ok()})
        )?;
        log.sync_data()?;
        result
    }
    pub fn describe(&self) -> Result<Value> {
        self.access("describe",|g,h|Ok(json!({"dataset":g.dataset,"version":h.version,"metrics":{"rain":"mm","temperature":"degC","flow":"m3/s"},"budget":g.budget,"crs":"EPSG:4326"})))
    }
    pub fn explain(&self, q: &Query) -> Result<Value> {
        self.access("explain", |g, h| {
            g.check(q)?;
            estimate(h, q)
        })
    }
    pub fn query(&self, q: &Query, cancel: &AtomicBool) -> Result<Value> {
        self.access("query", |g, h| {
            g.check(q)?;
            execute(&self.state.root, h, q, cancel, None)
        })
    }
    pub fn replay(&self, receipt: &Value) -> Result<Value> {
        self.access("replay", |g, h| {
            g.check(&serde_json::from_value(receipt["query"].clone())?)?;
            replay(&self.state.root, h, receipt)
        })
    }
    pub fn cursor(&self, q: &Query) -> Result<Cursor> {
        let r = self.query(q, &AtomicBool::new(false))?;
        Ok(Cursor {
            key: self.key,
            version: r["version"].as_u64().context("BAD_VERSION")?,
            rows: serde_json::from_value::<Vec<Value>>(r["groups"].clone())?.into_iter(),
        })
    }
    pub fn next(&self, c: &mut Cursor) -> Result<Option<Value>> {
        self.access("next", |_, h| {
            ensure!(c.key == self.key && h.version == c.version, "STALE_CURSOR");
            Ok(c.rows.next())
        })
    }
    pub fn export(&self, q: &Query, out: &mut dyn Write) -> Result<Value> {
        self.access("export", |g, h| {
            g.check(q)?;
            execute(&self.state.root, h, q, &AtomicBool::new(false), Some(out))
        })
    }
}
impl Grant {
    fn check(&self, q: &Query) -> Result<()> {
        ensure!(
            self.dataset == q.dataset && q.budget <= self.budget,
            "ACCESS_DENIED"
        );
        Ok(())
    }
}
