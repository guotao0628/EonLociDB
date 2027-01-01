//! Bound resident data pages. A page guard pins the frame by reference count.
use super::*;
use std::{
    io::{Seek, SeekFrom},
    sync::Arc,
};
pub(super) struct Pool {
    file: std::io::BufReader<File>,
    next: Option<u64>,
    pub sequential: u64,
    frames: BTreeMap<u64, (u64, Arc<[u8; PAGE]>)>,
    tick: u64,
    pub evictions: u64,
    capacity: usize,
    pub hits: u64,
}
impl Pool {
    pub(super) fn new(file: File, capacity: usize) -> Self {
        Self {
            file: std::io::BufReader::with_capacity(capacity.min(8) * PAGE, file),
            next: None,
            sequential: 0,
            frames: BTreeMap::new(),
            capacity,
            hits: 0,
            tick: 0,
            evictions: 0,
        }
    }
    pub(super) fn capacity(&self) -> usize {
        self.capacity
    }
    pub(super) fn pin(&mut self, no: u64) -> Result<Arc<[u8; PAGE]>> {
        self.tick += 1;
        if let Some((age, frame)) = self.frames.get_mut(&no) {
            *age = self.tick;
            self.hits += 1;
            return Ok(frame.clone());
        }
        if self.frames.len() >= self.capacity {
            let old = self
                .frames
                .iter()
                .filter(|(_, (_, v))| Arc::strong_count(v) == 1)
                .min_by_key(|(_, (age, _))| *age)
                .map(|(k, _)| *k)
                .context("BUFFER_EXHAUSTED")?;
            self.frames.remove(&old);
            self.evictions += 1;
        }
        if self.next == Some(no) {
            self.sequential += 1;
        } else {
            self.file.seek(SeekFrom::Start(
                no.checked_mul(PAGE as u64).context("PAGE_RANGE")?,
            ))?;
        }
        self.next = None;
        let mut data = [0; PAGE];
        self.file.read_exact(&mut data)?;
        self.next = no.checked_add(1);
        let guard = Arc::new(data);
        self.frames.insert(no, (self.tick, guard.clone()));
        Ok(guard)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recently_used_and_pinned_survive() -> Result<()> {
        let mut f = tempfile::tempfile()?;
        f.set_len((4 * PAGE) as u64)?;
        f.flush()?;
        let mut p = Pool::new(f, 2);
        p.pin(0)?;
        p.pin(1)?;
        let guard = p.pin(0)?;
        p.pin(2)?;
        assert!(!p.frames.contains_key(&1));
        p.pin(3)?;
        assert!(Arc::ptr_eq(&guard, &p.pin(0)?));
        assert_eq!(p.evictions, 2);
        drop(guard);
        p.pin(3)?;
        p.pin(1)?;
        assert!(!p.frames.contains_key(&0));
        Ok(())
    }
    #[test]
    fn pins() -> Result<()> {
        let mut f = tempfile::tempfile()?;
        f.write_all(&[7; PAGE * 2])?;
        let mut p = Pool::new(f, 1);
        let guard = p.pin(0)?;
        assert!(Arc::ptr_eq(&guard, &p.pin(0)?));
        assert!(p.pin(1).is_err());
        drop(guard);
        assert_eq!(p.pin(1)?[0], 7);
        Ok(())
    }
}
