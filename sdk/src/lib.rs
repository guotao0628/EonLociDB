//! Client boundary for trusted local applications. Dropping Db releases the lock.
use anyhow::{Result, ensure};
use std::{path::Path, sync::atomic::AtomicBool};
pub mod local {
    pub use eonloci_session::local::{COLUMNS, ENGINE_VERSION, Order, ResultSet, Statement};
}
pub mod receipt_export {
    pub use eonloci_session::receipt_export::ExportReport;
}
use local::{Order, ResultSet, Statement};

pub struct Db(eonloci_session::Db);
impl Db {
    pub fn local(path: &Path, create: bool) -> Result<Self> {
        if create {
            ensure!(!path.try_exists()?, "DESTINATION_EXISTS")
        } else {
            ensure!(path.join("identity").is_file(), "NOT_A_DATABASE")
        }
        Ok(Self(eonloci_session::Db::local(path, create)?))
    }
    pub fn directory(&mut self) -> Result<serde_json::Value> {
        self.0.directory()
    }
    pub fn import_publish(&mut self, path: &Path) -> Result<String> {
        self.0.import_publish(path)
    }
    pub fn mapped(&mut self, bytes: &[u8]) -> Result<ResultSet> {
        self.0.mapped(bytes)
    }
    pub fn mapped_sql(&mut self, stmt: &Statement) -> Result<ResultSet> {
        self.0.mapped_sql(stmt)
    }
    pub fn mapped_next(&mut self, id: &str) -> Result<ResultSet> {
        self.0.mapped_next(id)
    }
    pub fn mapped_replay(&mut self, id: &str) -> Result<ResultSet> {
        self.0.mapped_replay(id)
    }
    pub fn sorted(&mut self, id: &str, order: Order) -> Result<ResultSet> {
        self.0.sorted(id, order)
    }
    pub fn check_result(&mut self, id: &str) -> Result<String> {
        self.0.check_result(id)
    }
    pub fn backup(&self, path: &Path) -> Result<()> {
        self.0.store.backup(path)
    }
    pub fn export_receipt(
        &mut self,
        id: &str,
        path: &Path,
        limit: usize,
        stop: &AtomicBool,
    ) -> Result<receipt_export::ExportReport> {
        self.0.export_receipt(id, path, limit, stop)
    }
}
