//! Local database sessions. Keep the exclusive writer on its owning thread.
pub mod local;
pub mod receipt_export;
pub mod series;
mod state;
use anyhow::{Context, Result, ensure};
use eonloci_core::{Key, Plan, Stats, run};
use eonloci_domain::model::*;
pub use eonloci_engine::Role;
pub use state::{Db, Execution, Receipt, now};
use std::{
    path::Path,
    sync::{Arc, RwLock, atomic::AtomicBool},
};

/// In-process generation handle. Active readers own the old immutable data
/// through the end of a request. Refresh after any publish or policy change.
#[derive(Clone)]
pub struct Readers(Arc<RwLock<Option<Arc<Snapshot>>>>);
impl Readers {
    pub fn pin(&self) -> Result<Arc<Snapshot>> {
        self.0
            .read()
            .map_err(|_| anyhow::anyhow!("REOPEN_REQUIRED"))?
            .clone()
            .context("ACCESS_DENIED")
    }
    pub fn query(&self, q: &QueryV1) -> Result<(Page, Stats)> {
        run(
            self.pin()?.as_ref(),
            q,
            0,
            Plan::Scan,
            &AtomicBool::new(false),
        )
    }
    pub fn refresh(&self, session: &Db, dataset: &str) -> Result<()> {
        let next = session
            .dir
            .current
            .get(dataset)
            .context("VERSION_GONE")
            .and_then(|v| session.get(v));
        let mut current = self
            .0
            .write()
            .map_err(|_| anyhow::anyhow!("REOPEN_REQUIRED"))?;
        *current = None;
        *current = Some(Arc::new(next?));
        Ok(())
    }
}
impl Db {
    pub fn readers(&self, dataset: &str) -> Result<Readers> {
        ensure!(!self.store.paged(), "FULL_SESSION_REQUIRED");
        let readers = Readers(Arc::new(RwLock::new(None)));
        readers.refresh(self, dataset)?;
        Ok(readers)
    }
    pub fn import(&mut self, path: &Path) -> Result<(Snapshot, bool, u64)> {
        self.write()?;
        let (s, runs) = eonloci_connect::prepare(path)?;
        let (fresh, spill) = self.stage(&s, runs)?;
        Ok((s, fresh, spill))
    }
    pub fn record(
        &self,
        page: &Page,
        query: QueryV1,
        offset: usize,
        after: Option<Key>,
        fields: Vec<String>,
        digest: String,
    ) -> Result<String> {
        self.record_ordered(page, query, offset, after, (fields, None), digest)
    }
    pub fn record_ordered(
        &self,
        page: &Page,
        query: QueryV1,
        offset: usize,
        after: Option<Key>,
        projection: (Vec<String>, Option<local::Order>),
        digest: String,
    ) -> Result<String> {
        let uuid = uuid::Uuid::new_v4();
        let key = uuid.to_string();
        let receipt = Receipt {
            fields: projection.0,
            order: projection.1,
            offset,
            after,
            last: page.rows.last().map(eonloci_core::row_key),
            digest,
            policy: self.dir.policy,
            expiry: now()? + 900,
            principal: format!("{:?}", self.store.role),
            next: page.truncated.then_some(offset + query.limit),
            query,
        };
        self.store.save_receipt(
            &uuid.simple().to_string(),
            &serde_json::to_vec(&(&key, receipt))?,
        )?;
        Ok(key)
    }
}
