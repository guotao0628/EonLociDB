//! Directory edits keep observation slots in place when the prefix still fits.
//! Validate the old generation before WAL sync, and stream it again at checkpoint.
use super::*;
use std::io::{BufReader, Seek};

fn refresh(
    input: &mut impl Read,
    id: [u8; 16],
    next: u64,
    i: usize,
    p: &mut [u8; PAGE],
) -> Result<()> {
    input.read_exact(p)?;
    ensure!(
        valid(p)
            && p[..8] == *b"EONDB001"
            && p[8..24] == id
            && number(p, 24) == next - 1
            && number(p, 32) == i as u64
            && short(p, 40) == PAGE,
        "CORRUPT_PAGE {i}"
    );
    p[24..32].copy_from_slice(&next.to_le_bytes());
    seal(p);
    Ok(())
}

impl Store {
    pub fn buffer_stats(&self) -> (usize, u64) {
        self.pool
            .as_ref()
            .map_or((0, 0), |p| (p.capacity(), p.sequential))
    }
    pub fn materialize(&mut self) -> Result<Records> {
        ensure!(self.paged() && !self.poison, "NOT_PAGED");
        let mut records = Records::new();
        for i in 0..self.total_pages {
            let page = self.page(i)?;
            for (k, v) in page {
                ensure!(records.insert(k, v).is_none(), "DUPLICATE_KEY");
            }
        }
        self.pool = None;
        self.partial = false;
        Ok(records)
    }

    // Only the directory namespace may be replaced through this API.
    pub fn commit_directory(&mut self, replacement: &Records) -> Result<()> {
        ensure!(self.role != Role::Reader, "ACCESS_DENIED");
        ensure!(!self.poison && self.paged(), "REOPEN_REQUIRED");
        ensure!(
            !replacement.is_empty() && replacement.keys().all(|k| k.starts_with("directory/")),
            "BAD_DIRECTORY"
        );
        let next = self
            .generation
            .checked_add(1)
            .context("GENERATION_OVERFLOW")?;
        let pages = self.total_pages as usize;
        let mut prefix = Records::new();
        let mut end = 0;
        for i in 0..pages {
            let page = self.page(i as u64)?;
            if !page.keys().any(|k| k.starts_with("directory/")) {
                break;
            }
            let last = page.keys().any(|k| k.as_str() >= "directory0");
            prefix.extend(page);
            end += 1;
            if last {
                break;
            }
        }
        ensure!(end > 0, "BAD_DIRECTORY");
        prefix.retain(|k, _| !k.starts_with("directory/"));
        prefix.extend(replacement.clone());
        let encoded = encode(self.id, next, &prefix)?;
        if encoded.len() != end * PAGE || end + 1 >= pages {
            let mut full = self.materialize()?;
            full.retain(|k, _| !k.starts_with("directory/"));
            full.extend(replacement.clone());
            return self.commit(&full);
        }
        let source = self.root.join(format!("data{}", self.generation % 2));
        let mut input = BufReader::with_capacity(32 * PAGE, File::open(source)?);
        // Reuse a bounded suffix during checkpoint. No change to format-1 pages.
        let cached = pages.min(512);
        let mut tail = Vec::with_capacity(cached * PAGE);
        self.commit_source_bytes = ((pages * 2 - cached) * PAGE) as u64;
        let mut sum = crc32fast::Hasher::new();
        let mut dirty = header(self.id, next, self.total_pages).to_vec();
        let mut page = [0; PAGE];
        for i in 0..pages {
            refresh(&mut input, self.id, next, i, &mut page)?;
            if i >= pages - cached {
                tail.extend_from_slice(&page);
            }
            if i < end {
                let new = &encoded[i * PAGE..(i + 1) * PAGE];
                if new != page {
                    dirty.extend_from_slice(new);
                }
                sum.update(new);
            } else {
                sum.update(&page);
            }
        }
        self.encoded_pages = end;
        self.dirty_pages = dirty.len() / PAGE - 1;
        dirty[..8].copy_from_slice(delta::MAGIC);
        dirty[48..56].copy_from_slice(&(self.dirty_pages as u64).to_le_bytes());
        let expected = sum.finalize();
        dirty[56..60].copy_from_slice(&expected.to_le_bytes());
        seal(&mut dirty[..PAGE]);
        budget::disk(
            &self.root,
            dirty.len() as u64 + (pages as u64 + 3) * PAGE as u64,
        )?;
        self.log_commit(&dirty)?;
        self.pool = None;
        let id = self.id;
        let target = self.root.join(format!("data{}", next % 2));
        let mut verify = crc32fast::Hasher::new();
        input.rewind()?;
        self.write_pages(&target, pages, |i, p| {
            if i >= pages - cached {
                let start = (i - (pages - cached)) * PAGE;
                p.copy_from_slice(&tail[start..start + PAGE]);
            } else {
                refresh(&mut input, id, next, i, p)?;
            }
            if i < end {
                p.copy_from_slice(&encoded[i * PAGE..(i + 1) * PAGE]);
            }
            verify.update(p);
            Ok(())
        })?;
        ensure!(verify.finalize() == expected, "BAD_DELTA_BASE");
        self.finish(next, pages as u64)?;
        self.poison = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn directory_growth_and_shrink() -> Result<()> {
        let t = tempfile::tempdir()?;
        Store::create(t.path())?;
        let (mut db, mut rows) = Store::open(t.path(), Role::Admin)?;
        rows.insert("directory/0".into(), vec![1; 7000]);
        for i in 0..64 {
            rows.insert(format!("obs/{i:04}"), vec![5; 7000]);
        }
        db.commit(&rows)?;
        drop(db);
        for len in [1, 3, 3, 1] {
            let (mut db, _) = Store::open_mode(t.path(), Role::Admin, true)?;
            let mut patch: Records = (0..len)
                .map(|i| (format!("directory/{i}"), vec![1; 7000]))
                .collect();
            patch.get_mut("directory/0").unwrap()[0] = db.generation as u8 + 1;
            let old = db.total_pages;
            db.commit_directory(&patch)?;
            if old == db.total_pages {
                assert_eq!(db.dirty_pages, 1);
                assert_eq!(db.encoded_pages, len);
            }
            if old > db.total_pages {
                assert_eq!(db.reclaimed_bytes, 2 * PAGE as u64);
            }
            drop(db);
            rows.retain(|k, _| !k.starts_with("directory/"));
            rows.extend(patch);
            assert_eq!(Store::open(t.path(), Role::Reader)?.1, rows);
        }
        Ok(())
    }
    #[test]
    fn reject_partial_access_or_corrupt_source() -> Result<()> {
        let t = tempfile::tempdir()?;
        Store::create(t.path())?;
        let (mut db, mut rows) = Store::open(t.path(), Role::Admin)?;
        rows.insert("directory/0".into(), vec![1; 7000]);
        for i in 0..10 {
            rows.insert(format!("obs/{i}"), vec![2; 7000]);
        }
        db.commit(&rows)?;
        drop(db);
        let d = Records::from([("directory/0".into(), vec![9; 7000])]);
        let (mut reader, _) = Store::open_mode(t.path(), Role::Reader, true)?;
        assert!(reader.commit_directory(&d).is_err());
        drop(reader);
        let path = t.path().join("data1");
        let mut bytes = read(&path)?;
        bytes[PAGE * 8 + 91] ^= 1;
        write_sync(&path, &bytes)?;
        let (mut writer, _) = Store::open_mode(t.path(), Role::Admin, true)?;
        assert!(writer.commit_directory(&rows).is_err());
        assert!(writer.commit_directory(&d).is_err());
        assert!(read(&t.path().join("wal"))?.is_empty());
        Ok(())
    }
}
