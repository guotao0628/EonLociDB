use super::*;
use serde_json::{Value, json};

impl Db {
    pub(crate) fn staged(&self) -> Result<Value> {
        self.admin()?;
        let mut list = vec![];
        for (_, v) in self.dir.batches.values() {
            if self.dir.published.contains(v) || !self.has_snapshot(v) {
                continue;
            }
            let s = self.raw(v)?;
            let m = s.manifest;
            let bytes: usize = ["snapshot", "obs", "zones", "index"]
                .iter()
                .map(|table| {
                    let prefix = format!("{table}/{v}/");
                    self.records
                        .range(prefix.clone()..)
                        .take_while(|(k, _)| k.starts_with(&prefix))
                        .map(|(k, b)| k.len() + b.len())
                        .sum::<usize>()
                })
                .sum();
            list.push(json!({"dataset_id":m.dataset_id,"batch":m.batch_id,"version_id":v,"parent":m.parent,
                "logical_bytes":bytes,"parent_conflict":self.dir.current.get(&m.dataset_id)!=m.parent.as_ref()}));
        }
        Ok(json!(list))
    }

    pub(crate) fn deep(&self) -> Result<Value> {
        let mut versions = BTreeMap::new();
        let mut removed = 0;
        let mut staged = 0;
        let mut legacy_missing = vec![];
        for (key, (digest, v)) in &self.dir.batches {
            if !self.has_snapshot(v) {
                ensure!(!self.dir.published.contains(v), "MISSING_SNAPSHOT");
                if self.dir.removed.contains(v) {
                    removed += 1
                } else {
                    legacy_missing.push(v)
                }
                continue;
            }
            let s = self.raw(v)?;
            let m = &s.manifest;
            ensure!(
                !self.dir.removed.contains(v)
                    && v == &m.version_id
                    && *key == format!("{}:{}", m.dataset_id, m.batch_id)
                    && *digest == s.source_digest
                    && versions.insert(v.clone(), m.dataset_id.clone()).is_none(),
                "BAD_BATCH"
            );
            let n = s.observations.len();
            for i in 0..n {
                ensure!(
                    self.records.contains_key(&format!("obs/{v}/{i:010}")),
                    "BAD_COUNT"
                );
            }
            if let Some(count) = self.dir.counts.get(v) {
                ensure!(*count == n, "BAD_COUNT");
                let expected: Vec<_> = s
                    .observations
                    .chunks(BLOCK)
                    .map(|r| Zone::summarize(r.iter()))
                    .collect();
                ensure!(
                    blob(&self.records, &format!("zones/{v}"))? == serde_json::to_vec(&expected)?,
                    "BAD_ZONES"
                );
            } else if self.dir.published.contains(v) {
                ensure!(self.index(&s).is_some_and(|i| i.valid_for(&s)), "BAD_INDEX");
            }
            if !self.dir.published.contains(v) {
                staged += 1
            }
        }
        for v in self.dir.published.iter().chain(self.dir.counts.keys()) {
            ensure!(versions.contains_key(v), "ORPHAN_VERSION");
        }
        for (key, v) in &self.dir.current {
            ensure!(
                self.dir.published.contains(v) && versions.get(v) == Some(key),
                "BAD_CURRENT"
            );
        }
        for k in self.records.keys() {
            if let Some((table, rest)) = k.split_once('/')
                && matches!(table, "snapshot" | "obs" | "index" | "zones")
            {
                let v = rest.split('/').next().context("BAD_VERSION_KEY")?;
                ensure!(versions.contains_key(v), "ORPHAN_RECORD");
            }
        }
        let mut receipts = 0;
        let mut revoked = 0;
        let mut gone = 0;
        let mut expired = 0;
        let time = now()?;
        let mut check = |r: &Receipt| -> Result<()> {
            receipts += 1;
            r.query.validate()?;
            let v = r.query.version_id.as_ref().context("BAD_RECEIPT_VERSION")?;
            if !self.dir.published.contains(v) {
                gone += 1
            } else {
                ensure!(
                    versions.get(v) == Some(&r.query.dataset_id),
                    "BAD_RECEIPT_VERSION"
                );
            }
            if r.policy != self.dir.policy || self.dir.revoked.contains(&r.query.dataset_id) {
                revoked += 1
            }
            if r.next.is_some() && r.expiry <= time {
                expired += 1
            }
            Ok(())
        };
        for r in self.dir.receipts.values() {
            check(r)?
        }
        self.store.receipts(|key, bytes| {
            let (id, r): (String, Receipt) = serde_json::from_slice(bytes)?;
            ensure!(
                uuid::Uuid::parse_str(&id)?.simple().to_string() == key,
                "BAD_RECEIPT"
            );
            check(&r)
        })?;
        Ok(
            json!({"generation":self.store.generation,"published":self.dir.published.len(),"staged":staged,
            "removed":removed,"legacy_missing_or_deleted":legacy_missing,"receipts":receipts,"policy_invalid":revoked,
            "version_gone":gone,"expired_cursors":expired,"degraded":self.store.degraded,
            "receipt_inventory":if self.store.check_manifest()?{"verified"}else{"unknown_without_manifest"}}),
        )
    }
}
