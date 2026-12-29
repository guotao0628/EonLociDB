//! Bound resident data pages. A page guard pins the frame by reference count.
use super::*;
use std::{
    io::{Seek, SeekFrom},
    rc::Rc,
};
pub(super) struct Pool {
    file: File,
    frames: BTreeMap<u64, Rc<[u8; PAGE]>>,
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
        }
    }
    pub(super) fn pin(&mut self, no: u64) -> Result<Rc<[u8; PAGE]>> {
        if let Some(frame) = self.frames.get(&no) {
            self.hits += 1;
            return Ok(frame.clone());
        }
        if self.frames.len() >= self.capacity {
            let old = self
                .frames
                .iter()
                .find(|(_, v)| Rc::strong_count(v) == 1)
                .map(|(k, _)| *k)
                .context("BUFFER_EXHAUSTED")?;
            self.frames.remove(&old);
        }
        self.file.seek(SeekFrom::Start(
            no.checked_mul(PAGE as u64).context("PAGE_RANGE")?,
        ))?;
        let mut data = [0; PAGE];
        self.file.read_exact(&mut data)?;
        let guard = Rc::new(data);
        self.frames.insert(no, guard.clone());
        Ok(guard)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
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
