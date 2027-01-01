//! Repeat the pinned query from the beginning, independent of the displayed page.
use crate::{Db, Plan, local::project};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    io::{BufWriter, Write},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use tempfile::NamedTempFile;

#[derive(serde::Serialize, Debug)]
pub struct ExportReport {
    pub version_id: String,
    pub emitted: usize,
    pub sha256: String,
    pub fields: Vec<String>,
}

impl Db {
    /// Only publish a complete, reauthorized result. Cancellation is cooperative.
    pub fn export_receipt(
        &mut self,
        id: &str,
        path: &Path,
        max_rows: usize,
        cancel: &AtomicBool,
    ) -> Result<ExportReport> {
        let check = || {
            ensure!(!cancel.load(Ordering::Acquire), "CANCELLED");
            Ok::<(), anyhow::Error>(())
        };
        check()?;
        ensure!(max_rows > 0, "EXPORT_LIMIT");
        ensure!(
            path.extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("jsonl")),
            "EXPORT_FORMAT"
        );
        ensure!(!path.try_exists()?, "DESTINATION_EXISTS");
        let r = self.receipt(id, false)?;
        self.check_result(id)?;
        check()?;
        let mut q = r.query;
        let version_id = q.version_id.clone().context("VERSION_REQUIRED")?;
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut tmp = NamedTempFile::new_in(parent)?;
        let mut out = BufWriter::new(tmp.as_file_mut());
        let mut sha = Sha256::new();
        let mut emitted = 0;
        let mut after = None;
        q.limit = 1000;
        loop {
            check()?;
            let e = if let Some(o) = &r.order {
                self.ordered(&mut q, o, emitted)?
            } else {
                self.query(&mut q, Plan::Both, true, 0, after.as_ref())?
            };
            ensure!(e.stats.matched <= max_rows, "EXPORT_LIMIT");
            ensure!(e.page.version_id == version_id, "VERSION_GONE");
            let (mut page, _) = project(&e.page, &r.fields)?;
            if r.fields.is_empty() {
                page.sort_all_objects();
            }
            for row in page["rows"].as_array().context("INVALID_ROWS")? {
                check()?;
                ensure!(emitted < max_rows, "EXPORT_LIMIT");
                let mut line = serde_json::to_vec(row)?;
                line.push(b'\n');
                out.write_all(&line)?;
                sha.update(&line);
                emitted += 1;
            }
            if !e.page.truncated {
                ensure!(emitted == e.stats.matched, "EXPORT_MISMATCH");
                break;
            }
            let last = eonloci_core::row_key(e.page.rows.last().context("EMPTY_CURSOR")?);
            ensure!(after.as_ref() != Some(&last), "STALLED_CURSOR");
            after = Some(last);
        }
        out.flush()?;
        drop(out);
        tmp.as_file().sync_all()?;
        check()?;
        tmp.persist_noclobber(path).map_err(|e| e.error)?;
        Ok(ExportReport {
            version_id,
            emitted,
            sha256: format!("{:x}", sha.finalize()),
            fields: r.fields,
        })
    }
}
