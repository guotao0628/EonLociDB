//! Single-writer copy-on-checkpoint store. Logical records are independent of page slots.
mod backup;
mod budget;
mod delta;
fn sync_dir(path: &Path) -> Result<()> {
    #[cfg(unix)]
    File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}
fn fault(stage: &str) -> Result<()> {
    ensure!(
        !cfg!(debug_assertions) || std::env::var("EON_TEST_IO").as_deref() != Ok(stage),
        "IO_INJECTED {stage}"
    );
    Ok(())
}
mod dirty;
mod pool;
use anyhow::{Context, Result, ensure};
use crc32fast::hash;
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};
pub const PAGE: usize = 8192;
const END: usize = PAGE - 4;
const MAX: usize = 256 * 1024 * 1024;
pub type Records = BTreeMap<String, Vec<u8>>;
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Role {
    Admin,
    Publisher,
    Reader,
}
// A concurrent Unix fork may briefly retain a descriptor for the same open file
// description. Closing our descriptor alone need not release flock immediately.
struct DirectoryLock(File);
impl Drop for DirectoryLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}
pub struct Store {
    root: PathBuf,
    _lock: DirectoryLock,
    id: [u8; 16],
    pub generation: u64,
    pub pages_read: u64,
    pub wal_bytes: usize,
    pub encoded_pages: usize,
    pub dirty_pages: usize,
    pub reclaimed_bytes: u64,
    pub data_bytes_written: usize,
    pub role: Role,
    pub degraded: bool,
    poison: bool,
    pool: Option<pool::Pool>,
    pub total_pages: u64,
    partial: bool,
}
fn write_sync(p: &Path, bytes: &[u8]) -> Result<()> {
    let mut f = File::create(p)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}
fn read(p: &Path) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    File::open(p)?
        .take(MAX as u64 + PAGE as u64 + 1)
        .read_to_end(&mut data)?;
    ensure!(data.len() <= MAX + PAGE, "BUFFER_LIMIT");
    Ok(data)
}
fn number(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(b[off..off + 8].try_into().unwrap())
}
fn short(b: &[u8], off: usize) -> usize {
    u16::from_le_bytes(b[off..off + 2].try_into().unwrap()) as usize
}
fn put(b: &mut [u8], off: usize, n: usize) {
    b[off..off + 2].copy_from_slice(&(n as u16).to_le_bytes())
}
fn seal(b: &mut [u8]) {
    let crc = hash(&b[..END]);
    b[END..].copy_from_slice(&crc.to_le_bytes())
}
fn valid(b: &[u8]) -> bool {
    b.len() == PAGE && hash(&b[..END]).to_le_bytes() == b[END..]
}
fn header(id: [u8; 16], seq: u64, n: u64) -> [u8; PAGE] {
    let mut b = [0; PAGE];
    b[..8].copy_from_slice(b"EONDB001");
    b[8..24].copy_from_slice(&id);
    b[24..32].copy_from_slice(&seq.to_le_bytes());
    b[32..40].copy_from_slice(&n.to_le_bytes());
    put(&mut b, 40, PAGE);
    seal(&mut b);
    b
}
fn encode(id: [u8; 16], seq: u64, rows: &Records) -> Result<Vec<u8>> {
    let mut out = vec![];
    let mut p = header(id, seq, 0);
    let (mut count, mut top) = (0, END);
    let mut observations = false;
    for (key, data) in rows {
        let obs = key.starts_with("obs/");
        let boundary = obs != observations && count > 0;
        observations = obs;
        let size = 2 + key.len() + data.len();
        ensure!(size <= END - 52, "ROW_TOO_LARGE");
        if boundary || top < 52 + 4 * count + size {
            put(&mut p, 42, count);
            put(&mut p, 44, top);
            seal(&mut p);
            out.extend_from_slice(&p);
            ensure!(out.len() < MAX, "WRITE_SET_FULL");
            p = header(id, seq, (out.len() / PAGE) as u64);
            count = 0;
            top = END;
        }
        top -= size;
        put(&mut p, 48 + 4 * count, top);
        put(&mut p, 50 + 4 * count, size);
        put(&mut p, top, key.len());
        p[top + 2..top + 2 + key.len()].copy_from_slice(key.as_bytes());
        p[top + 2 + key.len()..top + size].copy_from_slice(data);
        count += 1;
    }
    put(&mut p, 42, count);
    put(&mut p, 44, top);
    seal(&mut p);
    out.extend_from_slice(&p);
    Ok(out)
}
fn decode(id: [u8; 16], seq: u64, bytes: &[u8]) -> Result<Records> {
    ensure!(
        !bytes.is_empty() && bytes.len().is_multiple_of(PAGE),
        "TRUNCATED_PAGE"
    );
    let mut rows = Records::new();
    for (i, p) in bytes.as_chunks::<PAGE>().0.iter().enumerate() {
        decode_page(id, seq, i, p, &mut rows)?;
    }
    Ok(rows)
}
fn decode_page(id: [u8; 16], seq: u64, i: usize, p: &[u8], rows: &mut Records) -> Result<()> {
    ensure!(
        valid(p)
            && p[..8] == *b"EONDB001"
            && p[8..24] == id
            && number(p, 24) == seq
            && number(p, 32) == i as u64
            && short(p, 40) == PAGE,
        "CORRUPT_PAGE {i}"
    );
    let count = short(p, 42);
    let mut end = END;
    ensure!(48 + 4 * count <= short(p, 44), "BAD_SLOTS");
    for j in 0..count {
        let at = short(p, 48 + 4 * j);
        let len = short(p, 50 + 4 * j);
        ensure!(
            len >= 2 && at >= 48 + 4 * count && at + len == end,
            "BAD_SLOT"
        );
        let k = short(p, at);
        ensure!(k + 2 <= len, "BAD_KEY");
        let name = std::str::from_utf8(&p[at + 2..at + 2 + k])?.to_owned();
        ensure!(
            rows.insert(name, p[at + 2 + k..end].to_vec()).is_none(),
            "DUPLICATE_KEY"
        );
        end = at;
    }
    ensure!(end == short(p, 44), "BAD_FREE_SPACE");
    Ok(())
}
// Only debug builds can terminate at deterministic test boundaries.
fn cut(name: &str) {
    if cfg!(debug_assertions) && std::env::var("EON_TEST_CRASH").as_deref() == Ok(name) {
        std::process::exit(86)
    }
}
impl Store {
    fn lock(root: &Path) -> Result<DirectoryLock> {
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(root.join("db.lock"))?;
        file.try_lock().context("DATABASE_BUSY")?;
        Ok(DirectoryLock(file))
    }
    pub fn create(root: &Path) -> Result<()> {
        fs::create_dir_all(root)?;
        let _guard = Self::lock(root)?;
        let marker = root.join(".initializing");
        let retry = marker.try_exists()? && !root.join("identity").try_exists()?;
        if retry {
            let pending = read(&marker)?;
            ensure!(
                pending.len() <= PAGE
                    && (pending.len() < PAGE
                        || valid(&pending)
                            && pending.starts_with(b"EONDB001")
                            && number(&pending, 24) == 0),
                "BAD_INIT_MARKER"
            );
            for slot in ["meta0", "meta1", "data0", "data1", "wal"] {
                let path = root.join(slot);
                if path.try_exists()? {
                    let bytes = read(&path)?;
                    ensure!(
                        bytes.len() <= PAGE
                            && (slot != "wal" || bytes.is_empty())
                            && (!valid(&bytes) || number(&bytes, 24) == 0),
                        "DIRECTORY_NOT_EMPTY"
                    );
                }
            }
        }
        for item in fs::read_dir(root)? {
            let f = item?;
            let n = f.file_name();
            ensure!(
                n == "db.lock"
                    || retry
                        && f.file_type()?.is_file()
                        && matches!(
                            n.to_str(),
                            Some(".initializing" | "data0" | "data1" | "meta0" | "meta1" | "wal")
                        ),
                "DIRECTORY_NOT_EMPTY"
            );
        }
        let id = *uuid::Uuid::new_v4().as_bytes();
        write_sync(&marker, &header(id, 0, 0))?;
        sync_dir(root)?;
        let bytes = encode(id, 0, &Records::new())?;
        for i in 0..2 {
            write_sync(&root.join(format!("data{i}")), &bytes)?;
            cut("init-data");
            fault("init-write")?;
            write_sync(&root.join(format!("meta{i}")), &header(id, 0, 1))?;
        }
        write_sync(&root.join("wal"), &[])?;
        sync_dir(root)?;
        fs::rename(marker, root.join("identity"))?;
        sync_dir(root)?;
        Ok(())
    }
    pub fn open(root: &Path, role: Role) -> Result<(Self, Records)> {
        Self::open_mode(root, role, false)
    }
    pub fn open_mode(root: &Path, role: Role, partial: bool) -> Result<(Self, Records)> {
        let lock = Self::lock(root)?;
        ensure!(!root.join(".initializing").try_exists()?, "INIT_INCOMPLETE");
        let image = root.join(backup::MANIFEST).try_exists()?;

        let b = read(&root.join("identity"))?;
        ensure!(b.len() == PAGE, "CORRUPT_IDENTITY");
        ensure!(&b[..8] == b"EONDB001", "UNSUPPORTED_FORMAT");
        ensure!(valid(&b), "CORRUPT_IDENTITY");
        let id = b[8..24].try_into().unwrap();
        let mut metas = vec![];
        for i in 0..2 {
            let path = root.join(format!("meta{i}"));
            if !path.try_exists()? {
                continue;
            }
            let m = read(&path)?;
            if valid(&m) {
                ensure!(
                    &m[..8] == b"EONDB001" && short(&m, 40) == PAGE,
                    "UNSUPPORTED_FORMAT"
                );
                ensure!(m[8..24] == id, "FOREIGN_DATABASE");
                metas.push((number(&m, 24), number(&m, 32)));
            }
        }
        let degraded = metas.len() == 1;
        let (seq, pages) = metas.into_iter().max().context("CORRUPT_METADATA")?;
        let mut db = Self {
            root: root.into(),
            _lock: lock,
            id,
            generation: seq,
            pages_read: 0,
            wal_bytes: 0,
            encoded_pages: 0,
            dirty_pages: 0,
            reclaimed_bytes: 0,
            data_bytes_written: 0,
            role: if degraded || image {
                Role::Reader
            } else {
                role
            },
            degraded,
            poison: false,
            pool: None,
            total_pages: pages,
            partial,
        };
        let log = root.join("wal");
        let wal = read(&log)?;
        if image {
            ensure!(wal.is_empty(), "BACKUP_WAL_NOT_EMPTY");
            db.check_manifest()?;
        }
        if degraded {
            ensure!(wal.is_empty(), "DEGRADED_WAL");
            // A single mirror can only establish a generation after a full read.
            let other = root.join(format!("data{}", 1 - seq % 2));
            if other.try_exists()? && other.metadata()?.len() > 0 {
                let mut first = [0; PAGE];
                File::open(other)?.read_exact(&mut first)?;
                ensure!(
                    valid(&first) && first[8..24] == id && number(&first, 24) <= seq,
                    "AMBIGUOUS_GENERATION"
                );
            }
            db.partial = false;
        }
        if !wal.is_empty() {
            if wal.ends_with(b"COMMIT01") {
                ensure!(wal.len() >= PAGE + 12, "CORRUPT_WAL");
                let n = wal.len() - 12;
                ensure!(
                    hash(&wal[..n]).to_le_bytes() == wal[n..n + 4],
                    "CORRUPT_WAL"
                );
                let next = number(&wal, 24);
                ensure!(next == seq || Some(next) == seq.checked_add(1), "WAL_GAP");
                let expanded;
                let data = if delta::delta(&wal) {
                    expanded = db.expand(&wal[..n])?;
                    &expanded[..]
                } else {
                    &wal[..n]
                };
                let rows = decode(id, next, data)?;
                db.pages_read = (data.len() / PAGE) as u64;
                db.checkpoint(next, data)?;
                db.total_pages = db.pages_read;
                db.partial = false; // Recovery decoded the full generation.
                return Ok((db, rows));
            }
            if delta::delta(&wal) {
                delta::incomplete(&wal, id, seq)?;
            } else {
                // An incomplete append may contain a partial data page or a prefix of the trailer.
                let (complete, tail) = wal.as_chunks::<PAGE>();
                if let Some(first) = complete.first() {
                    let generation = number(first, 24);
                    ensure!(
                        generation == seq || Some(generation) == seq.checked_add(1),
                        "WAL_GAP"
                    );
                    for (i, page) in complete.iter().enumerate() {
                        ensure!(
                            valid(page)
                                && page[8..24] == id
                                && number(page, 24) == generation
                                && number(page, 32) == i as u64,
                            "CORRUPT_WAL"
                        );
                    }
                }
                let magic = b"EONDB001";
                let checksum = hash(&wal[..complete.len() * PAGE]).to_le_bytes();
                let mut trailer = checksum.to_vec();
                trailer.extend(b"COMMIT01");
                ensure!(
                    tail.is_empty()
                        || magic.starts_with(tail)
                        || tail.starts_with(magic)
                        || (!complete.is_empty() && trailer.starts_with(tail)),
                    "BAD_WAL_TAIL"
                );
            }
            write_sync(&log, &[])?;
        }
        let file = File::open(root.join(format!("data{}", seq % 2)))?;
        ensure!(
            pages > 0
                && pages <= (MAX / PAGE) as u64
                && file.metadata()?.len() == pages * PAGE as u64,
            "TRUNCATED_PAGE"
        );
        let capacity = match std::env::var("EONLOCI_BUFFER_PAGES") {
            Ok(s) => s
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=4096).contains(n))
                .context("BAD_BUFFER_PAGES")?,
            Err(std::env::VarError::NotPresent) => 32,
            Err(_) => anyhow::bail!("BAD_BUFFER_PAGES"),
        };
        let mut pool = pool::Pool::new(file, capacity);
        let mut rows = Records::new();
        if db.partial {
            db.pool = Some(pool);
            return Ok((db, rows));
        }
        for no in 0..pages {
            let guard = pool.pin(no)?;
            decode_page(id, seq, no as usize, &guard[..], &mut rows)?;
            db.pages_read += 1;
        }
        Ok((db, rows))
    }
    pub fn paged(&self) -> bool {
        self.pool.is_some()
    }
    pub fn evictions(&self) -> u64 {
        self.pool.as_ref().map_or(0, |p| p.evictions)
    }
    pub fn hits(&self) -> u64 {
        self.pool.as_ref().map_or(0, |p| p.hits)
    }
    fn page(&mut self, no: u64) -> Result<Records> {
        let pool = self.pool.as_mut().context("NOT_PAGED")?;
        let hits = pool.hits;
        let p = pool.pin(no)?;
        if hits == pool.hits {
            self.pages_read += 1
        }
        let mut rows = Records::new();
        decode_page(self.id, self.generation, no as usize, &p[..], &mut rows)?;
        Ok(rows)
    }
    // The encoder visits sorted keys. Seek the first page ending at or after lo.
    pub fn range(&mut self, lo: &str, hi: &str) -> Result<Records> {
        let mut rows = Records::new();
        self.visit(lo, hi, |k, v| {
            ensure!(rows.insert(k, v).is_none(), "DUPLICATE_KEY");
            Ok(())
        })?;
        Ok(rows)
    }
    pub fn visit(
        &mut self,
        lo: &str,
        hi: &str,
        mut consume: impl FnMut(String, Vec<u8>) -> Result<()>,
    ) -> Result<()> {
        ensure!(lo < hi && self.paged(), "INVALID_RANGE");
        let (mut left, mut right) = (0, self.total_pages);
        while left < right {
            let mid = (left + right) / 2;
            let page = self.page(mid)?;
            if page.last_key_value().is_some_and(|(k, _)| k.as_str() >= lo) {
                right = mid
            } else {
                left = mid + 1
            }
        }
        for no in left..self.total_pages {
            for (k, v) in self.page(no)? {
                if k.as_str() >= hi {
                    return Ok(());
                }
                if k.as_str() >= lo {
                    consume(k, v)?;
                }
            }
        }
        Ok(())
    }
    fn checkpoint(&mut self, next: u64, data: &[u8]) -> Result<()> {
        let slot = next % 2;
        self.write_slot(&self.root.join(format!("data{slot}")), data)?;
        self.finish(next, (data.len() / PAGE) as u64)
    }
    fn finish(&mut self, next: u64, pages: u64) -> Result<()> {
        let slot = next % 2;
        cut("data");
        write_sync(
            &self.root.join(format!("meta{slot}")),
            &header(self.id, next, pages),
        )?;
        cut("meta");
        // Mirror the durable generation before retiring the WAL. Either metadata slot can then be lost.
        write_sync(
            &self.root.join(format!("meta{}", 1 - slot)),
            &header(self.id, next, pages),
        )?;
        write_sync(&self.root.join("wal"), &[])?;
        cut("reclaim");
        self.generation = next;
        if pages < self.total_pages {
            let retired = self.root.join(format!("data{}", 1 - slot));
            let size = pages * PAGE as u64;
            if let Ok(f) = OpenOptions::new().write(true).open(retired)
                && let Ok(meta) = f.metadata()
                && meta.len() > size
                && f.set_len(size).is_ok()
            {
                self.reclaimed_bytes = meta.len() - size;
            }
        }
        self.total_pages = pages;
        Ok(())
    }
    pub fn commit(&mut self, records: &Records) -> Result<()> {
        ensure!(!self.partial, "PARTIAL_COMMIT");
        ensure!(self.role != Role::Reader, "ACCESS_DENIED");
        ensure!(!self.poison, "REOPEN_REQUIRED");
        let seq = self
            .generation
            .checked_add(1)
            .context("GENERATION_OVERFLOW")?;
        let size = budget::encoded_size(records)?;
        budget::disk(&self.root, 2 * size as u64 + PAGE as u64 * 3)?;
        let bytes = encode(self.id, seq, records)?;
        debug_assert_eq!(bytes.len(), size);
        let delta = self.journal(seq, &bytes)?;
        let journal = delta.as_deref().unwrap_or(&bytes);
        self.encoded_pages = bytes.len() / PAGE;
        self.dirty_pages = delta
            .as_ref()
            .map_or(self.encoded_pages, |b| b.len() / PAGE - 1);
        self.log_commit(journal)?;
        self.checkpoint(seq, &bytes)?;
        self.poison = false;
        Ok(())
    }
    fn log_commit(&mut self, journal: &[u8]) -> Result<()> {
        self.wal_bytes = journal.len() + 12;
        self.poison = true;
        cut("before");
        let mut f = File::create(self.root.join("wal"))?;
        f.write_all(&journal[..PAGE / 2])?;
        cut("partial");
        fault("wal-write")?;
        f.write_all(&journal[PAGE / 2..])?;
        cut("append");
        fault("wal-sync")?;
        f.write_all(&hash(journal).to_le_bytes())?;
        f.write_all(b"COMMIT01")?;
        fault("commit-sync")?;
        f.sync_all()?;
        cut("synced");
        drop(f);
        Ok(())
    }
    fn receipt_path(&self, key: &str) -> Result<PathBuf> {
        ensure!(
            key.len() == 32 && key.bytes().all(|c| c.is_ascii_hexdigit()),
            "BAD_RECEIPT"
        );
        Ok(self.root.join(format!("{key}.receipt")))
    }
    pub fn save_receipt(&self, key: &str, bytes: &[u8]) -> Result<()> {
        ensure!(self.role != Role::Reader && !self.poison, "ACCESS_DENIED");
        let path = self.receipt_path(key)?;
        let tmp = path.with_extension("pending");
        let mut f = OpenOptions::new().create_new(true).write(true).open(&tmp)?;
        f.write_all(&self.id)?;
        f.write_all(bytes)?;
        f.write_all(&hash(bytes).to_le_bytes())?;
        f.sync_all()?;
        drop(f);
        cut("receipt");
        fault("receipt-sync")?;
        fs::rename(tmp, path)?;
        sync_dir(&self.root)?;
        Ok(())
    }
    pub fn receipt(&self, key: &str) -> Result<Vec<u8>> {
        let path = self.receipt_path(key)?;
        ensure!(
            fs::symlink_metadata(&path)
                .context("RECEIPT_NOT_FOUND")?
                .is_file(),
            "BAD_RECEIPT"
        );
        let b = read(&path)?;
        ensure!(
            b.len() >= 20
                && b[..16] == self.id
                && hash(&b[16..b.len() - 4]).to_le_bytes() == b[b.len() - 4..],
            "BAD_RECEIPT"
        );
        Ok(b[16..b.len() - 4].to_vec())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn releases_shared_description() -> Result<()> {
        let t = tempfile::tempdir()?;
        let lock = Store::lock(t.path())?;
        let duplicate = lock.0.try_clone()?;
        assert!(Store::lock(t.path()).is_err());
        drop(lock);
        let _new_owner = Store::lock(t.path())?;
        drop(duplicate);
        assert!(Store::lock(t.path()).is_err());
        Ok(())
    }
    #[test]
    fn slots() -> Result<()> {
        let mut r = Records::new();
        for n in 0..90 {
            r.insert(n.to_string(), vec![5; 900]);
        }
        let mut p = encode([2; 16], 3, &r)?;
        assert_eq!(decode([2; 16], 3, &p)?, r);
        assert!(decode([0; 16], 3, &p).is_err());
        p[50] ^= 1;
        assert!(decode([2; 16], 3, &p).is_err());
        p.pop();
        assert!(decode([2; 16], 3, &p).is_err());
        r.insert("x".into(), vec![0; PAGE]);
        assert!(encode([2; 16], 3, &r).is_err());
        Ok(())
    }
}

#[test]
fn partial_pages_never_commit() -> Result<()> {
    let t = tempfile::tempdir()?;
    Store::create(t.path())?;
    let (mut db, _) = Store::open(t.path(), Role::Admin)?;
    let rows: Records = (0..128)
        .map(|i| (format!("{i:04}"), vec![1; 6000]))
        .collect();
    db.commit(&rows)?;
    drop(db);
    let (mut db, empty) = Store::open_mode(t.path(), Role::Admin, true)?;
    assert!(db.commit(&empty).is_err());
    for (lo, hi) in [
        ("0000", "0001"),
        ("0050", "0058"),
        ("0127", "9999"),
        ("9998", "9999"),
    ] {
        assert_eq!(
            db.range(lo, hi)?,
            rows.range(lo.to_owned()..hi.to_owned())
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        );
    }
    assert!(db.pages_read < 64 && db.hits() > 0);
    Ok(())
}
