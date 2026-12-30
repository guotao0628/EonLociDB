mod audit;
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
    #[serde(default)]
    pub counts: BTreeMap<String, usize>,
    pub schema: u32,
    pub history: Vec<u32>,
    pub current: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub removed: BTreeSet<String>,
    pub published: BTreeSet<String>,
    pub batches: BTreeMap<String, (String, String)>,
    pub receipts: BTreeMap<String, Receipt>,
    pub revoked: BTreeSet<String>,
    pub policy: u64,
}
const BLOCK: usize = 256;
#[derive(Serialize, Deserialize)]
struct Zone(Time, Time, Bounds);
impl Zone {
    fn summarize<'a>(mut rows: impl Iterator<Item = &'a ReadingV1>) -> Self {
        let first = rows.next().expect("nonempty block");
        let [x, y] = first.point;
        let mut z = Self(first.observed_at, first.observed_at, [x, y, x, y]);
        for r in rows {
            z.0 = z.0.min(r.observed_at);
            z.1 = z.1.max(r.observed_at);
            for d in 0..2 {
                z.2[d] = z.2[d].min(r.point[d]);
                z.2[d + 2] = z.2[d + 2].max(r.point[d]);
            }
        }
        z
    }
    fn matches(&self, q: &QueryV1, plan: eonloci_core::Plan) -> bool {
        use eonloci_core::Plan;
        let time = self.1 >= q.time.from && self.0 < q.time.until;
        let [w, s, e, n] = self.2;
        let space = q
            .area
            .bbox
            .is_none_or(|[a, b, c, d]| w <= c && s <= d && e >= a && n >= b);
        match plan {
            Plan::Time => time,
            Plan::Space => space,
            Plan::Both => time && space,
            Plan::Scan => true,
        }
    }
}
pub struct Db {
    pub store: Store,
    pub dir: Directory,
    pub records: Records,
}
pub fn store_blob(records: &mut Records, key: &str, bytes: &[u8]) {
    let prefix = format!("{key}/");
    let stale: Vec<_> = records
        .range(prefix.clone()..format!("{key}0"))
        .filter(|(k, _)| {
            k.strip_prefix(&prefix)
                .and_then(|suffix| suffix.parse::<usize>().ok())
                .is_none_or(|i| i >= bytes.len().div_ceil(7000) || **k != format!("{prefix}{i:08}"))
        })
        .map(|(k, _)| k.clone())
        .collect();
    for k in stale {
        records.remove(&k);
    }
    for (i, block) in bytes.chunks(7000).enumerate() {
        let name = format!("{prefix}{i:08}");
        if records.get(&name).is_none_or(|prior| prior != block) {
            records.insert(name, block.to_vec());
        }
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
    pub fn open(path: &Path, role: Role, partial: bool) -> Result<Self> {
        let (mut store, mut records) = Store::open_mode(path, role, partial)?;
        if store.paged() {
            records = store.range("directory/", "directory0")?;
            ensure!(!records.is_empty(), "BAD_DIRECTORY")
        }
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
        if self.store.paged() {
            let mut replacement = Records::new();
            store_blob(
                &mut replacement,
                "directory",
                &serde_json::to_vec(&self.dir)?,
            );
            return self.store.commit_directory(&replacement);
        }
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
        if let Some((old, prior)) = self.dir.batches.get(&key) {
            ensure!(old == &s.source_digest, "IDEMPOTENCY_CONFLICT");
            ensure!(
                self.has_snapshot(prior),
                "BATCH_REMOVED_USE_NEW_BATCH_AND_VERSION"
            );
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
        let mut rows: Vec<_> = s.observations.iter().collect();
        rows.sort_by_key(|r| r.observed_at);
        // Build immutable summaries in physical order while the batch is resident.
        if rows.len() > BLOCK {
            let zones: Vec<_> = rows
                .chunks(BLOCK)
                .map(|block| Zone::summarize(block.iter().copied()))
                .collect();
            self.dir.counts.insert(version.clone(), rows.len());
            store_blob(
                &mut self.records,
                &format!("zones/{version}"),
                &serde_json::to_vec(&zones)?,
            );
        }
        for (i, r) in rows.into_iter().enumerate() {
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
            Self::push_row(&mut s, r)?;
        }
        Ok(s)
    }
    fn push_row(s: &mut Snapshot, r: &[u8]) -> Result<()> {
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
        s.observations.push(row);
        Ok(())
    }
    pub fn get(&self, v: &str) -> Result<Snapshot> {
        ensure!(self.dir.published.contains(v), "VERSION_GONE");
        let s = self.raw(v)?;
        self.allowed(&s.manifest.dataset_id)?;
        Ok(s)
    }
    fn fetch(&mut self, prefix: &str) -> Result<()> {
        self.records.extend(
            self.store
                .range(&format!("{prefix}/"), &format!("{prefix}0"))?,
        );
        Ok(())
    }
    pub fn metadata(&mut self, v: &str, need_count: bool) -> Result<(Snapshot, usize)> {
        ensure!(self.dir.published.contains(v), "VERSION_GONE");
        let count = self.dir.counts.get(v).copied();
        if self.store.paged() {
            self.records.clear();
            self.fetch(&format!("snapshot/{v}"))?;
            if need_count && count.is_none() {
                self.fetch(&format!("obs/{v}"))?;
            }
        }
        let s = self.get(v)?;
        let rows = count.unwrap_or(s.observations.len());
        Ok((s, rows))
    }
    pub fn resolve(&mut self, q: &mut QueryV1, plan: eonloci_core::Plan) -> Result<Snapshot> {
        q.validate()?;
        self.allowed(&q.dataset_id)?;
        let v = q
            .version_id
            .get_or_insert_with(|| {
                self.dir
                    .current
                    .get(&q.dataset_id)
                    .cloned()
                    .unwrap_or_default()
            })
            .clone();
        ensure!(self.dir.published.contains(&v), "VERSION_GONE");
        if self.store.paged() {
            self.records.clear();
            self.fetch(&format!("snapshot/{v}"))?;
            if let Some(&count) = self.dir.counts.get(&v) {
                let mut s = self.get(&v)?;
                ensure!(s.manifest.dataset_id == q.dataset_id, "VERSION_GONE");
                let mut intervals = Vec::new();
                if matches!(plan, eonloci_core::Plan::Scan) {
                    intervals.push((0, count));
                } else {
                    let key = format!("zones/{v}");
                    self.fetch(&key)?;
                    let zones: Vec<Zone> = serde_json::from_slice(&blob(&self.records, &key)?)?;
                    ensure!(zones.len() == count.div_ceil(BLOCK), "BAD_ZONES");
                    let mut i = 0;
                    while i < zones.len() {
                        if !zones[i].matches(q, plan) {
                            i += 1;
                            continue;
                        }
                        let lo = i * BLOCK;
                        while i < zones.len() && zones[i].matches(q, plan) {
                            i += 1
                        }
                        let hi = count.min(i * BLOCK);
                        intervals.push((lo, hi));
                    }
                }
                for (lo, hi) in intervals {
                    let mut expected = lo;
                    self.store.visit(
                        &format!("obs/{v}/{lo:010}"),
                        &format!("obs/{v}/{hi:010}"),
                        |key, r| {
                            ensure!(key == format!("obs/{v}/{expected:010}"), "BAD_COUNT");
                            expected += 1;
                            Self::push_row(&mut s, &r)
                        },
                    )?;
                    ensure!(expected == hi, "BAD_COUNT");
                }
                return Ok(s);
            } else {
                self.fetch(&format!("obs/{v}"))?;
                if !matches!(plan, eonloci_core::Plan::Scan) {
                    self.fetch(&format!("index/{v}"))?;
                }
            }
        }
        let s = self.get(&v)?;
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
    fn build(&mut self, s: &Snapshot) -> Result<bool> {
        if s.observations.len() > BLOCK {
            let v = &s.manifest.version_id;
            let zones: Vec<_> = s
                .observations
                .chunks(BLOCK)
                .map(|rows| Zone::summarize(rows.iter()))
                .collect();
            let key = format!("zones/{v}");
            let bytes = serde_json::to_vec(&zones)?;
            let prefix = format!("index/{v}/");
            let stale: Vec<_> = self
                .records
                .range(prefix..format!("index/{v}0"))
                .map(|(k, _)| k.clone())
                .collect();
            if stale.is_empty()
                && self.dir.counts.get(v) == Some(&s.observations.len())
                && blob(&self.records, &key).is_ok_and(|prior| prior == bytes)
            {
                return Ok(false);
            }
            for k in stale {
                self.records.remove(&k);
            }
            self.dir.counts.insert(v.clone(), s.observations.len());
            store_blob(&mut self.records, &key, &bytes);
            return Ok(true);
        }
        let bytes = serde_json::to_vec(&Indexes::build(s))?;
        let mut payload = digest(&bytes).into_bytes();
        payload.extend(bytes);
        if blob(&self.records, &format!("index/{}", s.manifest.version_id))
            .is_ok_and(|prior| prior == payload)
        {
            return Ok(false);
        }
        store_blob(
            &mut self.records,
            &format!("index/{}", s.manifest.version_id),
            &payload,
        );
        Ok(true)
    }
    pub fn reindex(&mut self, v: &str) -> Result<bool> {
        self.admin()?;
        let s = self.get(v)?;
        let changed = self.build(&s)?;
        if changed {
            self.save()?
        }
        Ok(changed)
    }
    pub fn publish(&mut self, v: &str, switch: bool) -> Result<()> {
        self.write()?;
        ensure!(!v.contains('/'), "BAD_ID");
        let ready = self.dir.counts.contains_key(v);
        if self.store.paged() {
            if switch || ready {
                self.fetch(&format!("snapshot/{v}"))?;
                if ready && !switch {
                    let key = format!("zones/{v}");
                    self.fetch(&key)?;
                    let zones: Vec<Zone> = serde_json::from_slice(&blob(&self.records, &key)?)?;
                    ensure!(
                        zones.len() == self.dir.counts[v].div_ceil(BLOCK),
                        "BAD_ZONES"
                    );
                }
            } else {
                self.records = self.store.materialize()?;
            }
        }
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
            if !ready {
                self.build(&s)?;
            }
        }
        self.dir.published.insert(v.into());
        self.dir.current.insert(m.dataset_id.clone(), v.into());
        self.save()
    }
    fn has_snapshot(&self, v: &str) -> bool {
        self.records.contains_key(&format!("snapshot/{v}/00000000"))
    }
    pub fn remove(&mut self, v: &str, staged: bool) -> Result<()> {
        self.admin()?;
        ensure!(
            !self.dir.current.values().any(|x| x == v),
            "CURRENT_VERSION"
        );
        ensure!(!v.contains('/') && self.has_snapshot(v), "VERSION_GONE");
        if staged {
            ensure!(!self.dir.published.contains(v), "NOT_STAGED");
        } else {
            ensure!(self.dir.published.remove(v), "VERSION_GONE");
        }
        self.dir.removed.insert(v.into());
        self.dir.counts.remove(v);
        for table in ["zones", "snapshot", "obs", "index"] {
            let prefix = format!("{table}/{v}/");
            self.records.retain(|k, _| !k.starts_with(&prefix))
        }
        self.save()
    }
    pub fn receipt(&self, id: &str, cursor: bool) -> Result<Receipt> {
        let r = if let Some(r) = self.dir.receipts.get(id) {
            r.clone()
        } else {
            let key = uuid::Uuid::parse_str(id).context("RECEIPT_NOT_FOUND")?;
            let (stored, r): (String, Receipt) =
                serde_json::from_slice(&self.store.receipt(&key.simple().to_string())?)?;
            ensure!(stored == id, "BAD_RECEIPT");
            r
        };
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
        let mut db = Db::open(t.path(), Role::Admin, false)?;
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
