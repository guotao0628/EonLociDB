use anyhow::{Context, Result, bail, ensure};
use eonloci_core::index::Indexes;
use eonloci_domain::model::*;
use eonloci_engine::{Records, Role, Store};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
pub fn now() -> Result<u64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Receipt {
    #[serde(default)]
    pub fields: Vec<String>,
    pub query: QueryV1,
    pub offset: usize,
    pub digest: String,
    pub policy: u64,
    pub expiry: u64,
    pub principal: String,
    pub next: Option<usize>,
}
#[derive(Serialize, Deserialize, Default)]
pub struct Directory {
    pub schema: u32,
    pub history: Vec<u32>,
    pub current: BTreeMap<String, String>,
    pub published: BTreeSet<String>,
    pub batches: BTreeMap<String, (String, String)>,
    pub receipts: BTreeMap<String, Receipt>,
    pub revoked: BTreeSet<String>,
    pub policy: u64,
}
pub struct Db {
    pub store: Store,
    pub dir: Directory,
    pub records: Records,
}
pub fn store_blob(records: &mut Records, key: &str, bytes: &[u8]) {
    let prefix = format!("{key}/");
    records.retain(|k, _| !k.starts_with(&prefix));
    for (i, block) in bytes.chunks(7000).enumerate() {
        records.insert(format!("{prefix}{i:08}"), block.to_vec());
    }
}
fn blob(records: &Records, key: &str) -> Result<Vec<u8>> {
    let prefix = format!("{key}/");
    let mut bytes = vec![];
    for (k, b) in records
        .range(prefix.clone()..)
        .take_while(|(k, _)| k.starts_with(&prefix))
    {
        ensure!(
            *k == format!("{prefix}{:08}", bytes.len() / 7000),
            "BAD_FRAGMENT"
        );
        bytes.extend(b)
    }
    ensure!(!bytes.is_empty(), "VERSION_GONE");
    Ok(bytes)
}
impl Db {
    pub fn open(path: &Path, role: Role) -> Result<Self> {
        let (store, records) = Store::open(path, role)?;
        let dir: Directory = if records.is_empty() {
            Directory::default()
        } else {
            serde_json::from_slice(&blob(&records, "directory")?)?
        };
        ensure!(dir.schema <= 1, "UNSUPPORTED_SCHEMA");
        Ok(Self {
            store,
            dir,
            records,
        })
    }
    pub fn save(&mut self) -> Result<()> {
        store_blob(
            &mut self.records,
            "directory",
            &serde_json::to_vec(&self.dir)?,
        );
        self.store.commit(&self.records)
    }
    pub fn migrate(&mut self) -> Result<()> {
        ensure!(self.store.role == Role::Admin, "ACCESS_DENIED");
        if self.dir.schema == 0 {
            self.dir.schema = 1;
            self.dir.history.push(1);
            self.save()?
        }
        Ok(())
    }
    pub fn admin(&self) -> Result<()> {
        ensure!(self.store.role == Role::Admin, "ACCESS_DENIED");
        Ok(())
    }
    pub fn write(&self) -> Result<()> {
        ensure!(self.store.role != Role::Reader, "ACCESS_DENIED");
        Ok(())
    }
    pub fn allowed(&self, dataset: &str) -> Result<()> {
        ensure!(!self.dir.revoked.contains(dataset), "ACCESS_DENIED");
        Ok(())
    }
    pub fn stage(&mut self, s: &Snapshot) -> Result<bool> {
        self.write()?;
        let m = &s.manifest;
        self.allowed(&m.dataset_id)?;
        let key = format!("{}:{}", m.dataset_id, m.batch_id);
        if let Some((old, _)) = self.dir.batches.get(&key) {
            ensure!(old == &s.source_digest, "IDEMPOTENCY_CONFLICT");
            return Ok(false);
        }
        ensure!(
            !self.dir.batches.values().any(|(_, v)| v == &m.version_id),
            "VERSION_CONFLICT"
        );
        ensure!(
            self.dir.current.get(&m.dataset_id) == m.parent.as_ref(),
            "PARENT_CONFLICT"
        );
        let version = &m.version_id;
        let base = Snapshot {
            manifest: s.manifest.clone(),
            source_digest: s.source_digest.clone(),
            stations: s.stations.clone(),
            observations: vec![],
            lines: s.lines.clone(),
            regions: s.regions.clone(),
            raster: s.raster.clone(),
        };
        store_blob(
            &mut self.records,
            &format!("snapshot/{version}"),
            &serde_json::to_vec(&base)?,
        );
        for (i, r) in s.observations.iter().enumerate() {
            self.records.insert(
                format!("obs/{version}/{i:010}"),
                serde_json::to_vec(&(
                    &r.observation_id,
                    &r.station_id,
                    r.observed_at,
                    r.rain_milli,
                    r.source_row,
                    &r.source_id,
                ))?,
            );
        }
        self.dir
            .batches
            .insert(key, (s.source_digest.clone(), version.clone()));
        self.save()?;
        Ok(true)
    }
    fn raw(&self, v: &str) -> Result<Snapshot> {
        ensure!(!v.contains('/'), "BAD_ID");
        let mut s: Snapshot =
            serde_json::from_slice(&blob(&self.records, &format!("snapshot/{v}"))?)?;
        let prefix = format!("obs/{v}/");
        for (_, r) in self
            .records
            .range(prefix.clone()..)
            .take_while(|(k, _)| k.starts_with(&prefix))
        {
            let row = if r.first() == Some(&b'[') {
                let (observation_id, station_id, observed_at, rain_milli, source_row, source_id): (
                    String,
                    String,
                    Time,
                    Option<i64>,
                    usize,
                    String,
                ) = serde_json::from_slice(r)?;
                let point = *s.stations.get(&station_id).context("STATION_GONE")?;
                ReadingV1 {
                    observation_id,
                    station_id,
                    observed_at,
                    rain_milli,
                    source_row,
                    source_id,
                    point,
                }
            } else {
                serde_json::from_slice(r)?
            };
            s.observations.push(row)
        }
        Ok(s)
    }
    pub fn get(&self, v: &str) -> Result<Snapshot> {
        ensure!(self.dir.published.contains(v), "VERSION_GONE");
        let s = self.raw(v)?;
        self.allowed(&s.manifest.dataset_id)?;
        Ok(s)
    }
    pub fn resolve(&self, q: &mut QueryV1) -> Result<Snapshot> {
        q.validate()?;
        self.allowed(&q.dataset_id)?;
        let v = q.version_id.get_or_insert_with(|| {
            self.dir
                .current
                .get(&q.dataset_id)
                .cloned()
                .unwrap_or_default()
        });
        let s = self.get(v)?;
        ensure!(s.manifest.dataset_id == q.dataset_id, "VERSION_GONE");
        Ok(s)
    }
    pub fn index(&self, s: &Snapshot) -> Option<Indexes> {
        let bytes = blob(&self.records, &format!("index/{}", s.manifest.version_id)).ok()?;
        if bytes.len() < 64 || bytes[..64] != *digest(&bytes[64..]).as_bytes() {
            return None;
        }
        serde_json::from_slice(&bytes[64..]).ok()
    }
    fn build(&mut self, s: &Snapshot) -> Result<()> {
        let bytes = serde_json::to_vec(&Indexes::build(s))?;
        let mut payload = digest(&bytes).into_bytes();
        payload.extend(bytes);
        store_blob(
            &mut self.records,
            &format!("index/{}", s.manifest.version_id),
            &payload,
        );
        Ok(())
    }
    pub fn reindex(&mut self, v: &str) -> Result<()> {
        self.admin()?;
        let s = self.get(v)?;
        self.build(&s)?;
        self.save()
    }
    pub fn publish(&mut self, v: &str, switch: bool) -> Result<()> {
        self.write()?;
        let s = self.raw(v)?;
        let m = &s.manifest;
        self.allowed(&m.dataset_id)?;
        if switch {
            self.admin()?;
            ensure!(self.dir.published.contains(v), "VERSION_GONE")
        } else if self.dir.published.contains(v) {
            return Ok(());
        } else {
            ensure!(
                self.dir.current.get(&m.dataset_id) == m.parent.as_ref(),
                "PARENT_CONFLICT"
            );
            self.build(&s)?;
        }
        self.dir.published.insert(v.into());
        self.dir.current.insert(m.dataset_id.clone(), v.into());
        self.save()
    }
    pub fn remove(&mut self, v: &str) -> Result<()> {
        self.admin()?;
        ensure!(
            !self.dir.current.values().any(|x| x == v),
            "CURRENT_VERSION"
        );
        ensure!(self.dir.published.remove(v), "VERSION_GONE");
        for table in ["snapshot", "obs", "index"] {
            let prefix = format!("{table}/{v}/");
            self.records.retain(|k, _| !k.starts_with(&prefix))
        }
        self.save()
    }
    pub fn receipt(&self, id: &str, cursor: bool) -> Result<&Receipt> {
        let r = self.dir.receipts.get(id).context("RECEIPT_NOT_FOUND")?;
        self.allowed(&r.query.dataset_id)?;
        ensure!(
            r.principal == format!("{:?}", self.store.role) && r.policy == self.dir.policy,
            "ACCESS_DENIED"
        );
        if cursor && (r.expiry <= now()? || r.next.is_none()) {
            bail!("CURSOR_EXPIRED")
        }
        Ok(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn expiry() -> Result<()> {
        let t = tempfile::tempdir()?;
        Store::create(t.path())?;
        let mut db = Db::open(t.path(), Role::Admin)?;
        let q = serde_json::from_str(include_str!("../../../fixtures/rain/query.json"))?;
        db.dir.receipts.insert(
            "id".into(),
            Receipt {
                query: q,
                offset: 0,
                fields: vec![],
                digest: "".into(),
                policy: 0,
                expiry: 0,
                principal: "Admin".into(),
                next: Some(1),
            },
        );
        assert!(db.receipt("id", true).is_err());
        assert!(db.receipt("id", false).is_ok());
        Ok(())
    }
}
