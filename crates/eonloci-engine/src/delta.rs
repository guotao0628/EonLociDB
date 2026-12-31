//! Log changed pages relative to the still-durable opposite slot.
//! Both slots remain ordinary format-1 files after checkpoint.
use super::*;
use std::io::{Seek, SeekFrom};

pub(super) const MAGIC: &[u8; 8] = b"EONDL001";
pub(super) fn delta(b: &[u8]) -> bool {
    b.starts_with(MAGIC) || (!b.is_empty() && MAGIC.starts_with(b))
}

pub(super) fn checked_header(b: &[u8], id: [u8; 16], generation: u64) -> Result<(u64, usize)> {
    ensure!(
        b.len() >= PAGE && valid(&b[..PAGE]) && b[8..24] == id,
        "CORRUPT_DELTA"
    );
    let next = number(b, 24);
    ensure!(
        next > 0 && (next == generation || generation.checked_add(1) == Some(next)),
        "WAL_GAP"
    );
    let count = number(b, 32);
    ensure!(count > 0 && count <= (MAX / PAGE) as u64, "BAD_PAGE_COUNT");
    Ok((next, count as usize))
}
pub(super) fn incomplete(b: &[u8], id: [u8; 16], generation: u64) -> Result<()> {
    if b.len() < PAGE {
        return Ok(());
    }
    let (next, count) = checked_header(b, id, generation)?;
    let expected = number(b, 48);
    ensure!(
        expected < count as u64 && (b.len() as u64) <= (expected + 1) * PAGE as u64 + 11,
        "BAD_WAL_TAIL"
    );
    for p in b[PAGE..].as_chunks::<PAGE>().0 {
        ensure!(
            valid(p) && p[8..24] == id && number(p, 24) == next && number(p, 32) < count as u64,
            "CORRUPT_DELTA"
        );
    }
    let end = (expected as usize + 1) * PAGE;
    if b.len() > end {
        let mut footer = hash(&b[..end]).to_le_bytes().to_vec();
        footer.extend(b"COMMIT01");
        ensure!(footer.starts_with(&b[end..]), "BAD_WAL_TAIL");
    }
    Ok(())
}
impl Store {
    pub(super) fn journal(&mut self, next: u64, data: &[u8]) -> Result<Option<Vec<u8>>> {
        let pages = data.len() / PAGE;
        if pages < 3 {
            return Ok(None);
        }
        let mut source = std::io::BufReader::with_capacity(
            16 * PAGE,
            File::open(self.root.join(format!("data{}", self.generation % 2)))?,
        );
        let mut prev = [0; PAGE];
        let mut out = header(self.id, next, pages as u64).to_vec();
        for (i, page) in data.as_chunks::<PAGE>().0.iter().enumerate() {
            if (i as u64) < self.total_pages {
                source.read_exact(&mut prev)?;
                self.commit_source_bytes += PAGE as u64;
                if prev[..24] == page[..24]
                    && number(&prev, 24) == self.generation
                    && prev[32..END] == page[32..END]
                    && valid(&prev)
                {
                    continue;
                }
            }
            if out.len() + PAGE >= data.len() {
                return Ok(None);
            }
            out.extend(page);
        }
        let changes = (out.len() / PAGE - 1) as u64;
        out[..8].copy_from_slice(MAGIC);
        out[48..56].copy_from_slice(&changes.to_le_bytes());
        out[56..60].copy_from_slice(&hash(data).to_le_bytes());
        seal(&mut out[..PAGE]);
        Ok(Some(out))
    }
    #[cfg(test)]
    pub(super) fn expand(&self, b: &[u8]) -> Result<Vec<u8>> {
        let (next, count) = checked_header(b, self.id, self.generation)?;
        ensure!(
            b.len().is_multiple_of(PAGE) && number(b, 48) == (b.len() / PAGE - 1) as u64,
            "CORRUPT_DELTA"
        );
        let mut data = read(&self.root.join(format!("data{}", (next - 1) % 2)))?;
        data.resize(count * PAGE, 0);
        let mut changes = b[PAGE..].as_chunks::<PAGE>().0.iter().peekable();
        for (i, p) in data.as_chunks_mut::<PAGE>().0.iter_mut().enumerate() {
            if changes
                .peek()
                .is_some_and(|q| number(&q[..], 32) == i as u64)
            {
                p.copy_from_slice(changes.next().unwrap());
            } else {
                ensure!(valid(p) && number(p, 24) == next - 1, "BAD_DELTA_BASE");
                p[24..32].copy_from_slice(&next.to_le_bytes());
                seal(p);
            }
        }
        ensure!(
            changes.next().is_none() && hash(&data).to_le_bytes() == b[56..60],
            "CORRUPT_DELTA"
        );
        Ok(data)
    }
    // Compare against the target slot independently: it can be two generations old.
    pub(super) fn write_slot(&mut self, path: &Path, data: &[u8]) -> Result<()> {
        self.write_pages(path, data.len() / PAGE, |i, p| {
            p.copy_from_slice(&data[i * PAGE..(i + 1) * PAGE]);
            Ok(())
        })
    }
    pub(super) fn write_pages(
        &mut self,
        path: &Path,
        count: usize,
        mut fill: impl FnMut(usize, &mut [u8; PAGE]) -> Result<()>,
    ) -> Result<()> {
        let mut f = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        let old = f.metadata()?.len();
        let mut prior = [0; PAGE];
        self.data_bytes_written = 0;
        let mut buf = [0; PAGE];
        let mut batch = Vec::with_capacity(32 * PAGE);
        for i in 0..count {
            fill(i, &mut buf)?;
            let p = &buf;
            let offset = (i * PAGE) as u64;
            let existing = offset + PAGE as u64 <= old;
            if existing {
                f.read_exact(&mut prior)?;
            }
            if existing && prior[..24] == p[..24] && prior[32..END] == p[32..END] {
                f.seek(SeekFrom::Start(offset + 24))?;
                f.write_all(&p[24..32])?;
                f.seek(SeekFrom::Start(offset + END as u64))?;
                f.write_all(&p[END..])?;
                self.data_bytes_written += 12;
            } else {
                if existing {
                    f.seek(SeekFrom::Start(offset))?;
                }
                if existing || i == 0 {
                    f.write_all(p)?;
                } else {
                    batch.extend_from_slice(p);
                    if batch.len() >= 32 * PAGE || i + 1 == count {
                        f.write_all(&batch)?;
                        batch.clear();
                    }
                }
                self.data_bytes_written += PAGE;
            }
            if i == 0 {
                cut("page")
            }
        }
        f.set_len((count * PAGE) as u64)?;
        f.sync_all()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changes_replay_and_shrink() -> Result<()> {
        let t = tempfile::tempdir()?;
        Store::create(t.path())?;
        let (mut db, mut rows) = Store::open(t.path(), Role::Admin)?;
        for n in 0..50 {
            rows.insert(format!("{n:03}"), vec![2; 7000]);
        }
        db.commit(&rows)?;
        rows.insert("005".into(), vec![9; 7000]);
        db.commit(&rows)?;
        assert_eq!(db.wal_bytes, 2 * PAGE + 12);
        rows.insert("005".into(), vec![4; 7000]);
        db.commit(&rows)?;
        assert_eq!(db.data_bytes_written, PAGE + 49 * 12);
        rows.remove("049");
        let bytes = encode(db.id, 4, &rows)?;
        let journal = db.journal(4, &bytes)?.unwrap();
        assert_eq!(journal.len(), PAGE);
        assert_eq!(db.expand(&journal)?, bytes);
        db.commit(&rows)?;
        rows.insert("050".to_owned(), vec![6; 7000]);
        let data = encode(db.id, 5, &rows)?;
        let mut wal = db.journal(5, &data)?.unwrap();
        assert_eq!(db.expand(&wal)?, data);
        for len in [1, 100, PAGE, PAGE + 9, wal.len()] {
            incomplete(&wal[..len], db.id, 4)?;
        }
        wal.extend(hash(&wal).to_le_bytes());
        wal.extend(b"COMMIT01");
        drop(db);
        let mut broken = wal.clone();
        broken[PAGE + 78] ^= 1;
        write_sync(&t.path().join("wal"), &broken)?;
        assert!(Store::open(t.path(), Role::Reader).is_err());
        write_sync(&t.path().join("wal"), &wal)?;
        let (store, result) = Store::open(t.path(), Role::Reader)?;
        assert_eq!(result, rows);
        assert_eq!(store.generation, 5);
        drop(store);
        assert_eq!(Store::open(t.path(), Role::Reader)?.1, rows);
        Ok(())
    }
}
