//! Bound resident data pages. A page guard pins the frame by reference count.
use super::*;
use std::{
    io::{Seek, SeekFrom},
    rc::Rc,
};
pub(super) struct Pool {
    file: File,
    frames: BTreeMap<u64, (u64, Rc<[u8; PAGE]>)>,
    tick: u64,
    pub evictions: u64,
    capacity: usize,
    pub hits: u64,
}
impl Pool {
    pub(super) fn new(file: File, capacity: usize) -> Self {
        Self {
            file,
            frames: BTreeMap::new(),
            capacity,
            hits: 0,
            tick: 0,
            evictions: 0,
        }
    }
    pub(super) fn pin(&mut self, no: u64) -> Result<Rc<[u8; PAGE]>> {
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
                .filter(|(_, (_, v))| Rc::strong_count(v) == 1)
                .min_by_key(|(_, (age, _))| *age)
                .map(|(k, _)| *k)
                .context("BUFFER_EXHAUSTED")?;
            self.frames.remove(&old);
            self.evictions += 1;
        }
        self.file.seek(SeekFrom::Start(
            no.checked_mul(PAGE as u64).context("PAGE_RANGE")?,
        ))?;
        let mut data = [0; PAGE];
        self.file.read_exact(&mut data)?;
        let guard = Rc::new(data);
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
        assert!(Rc::ptr_eq(&guard, &p.pin(0)?));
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
        assert!(Rc::ptr_eq(&guard, &p.pin(0)?));
        assert!(p.pin(1).is_err());
        drop(guard);
        assert_eq!(p.pin(1)?[0], 7);
        Ok(())
    }
}
