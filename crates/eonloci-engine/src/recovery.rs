//! Validate a committed journal before touching the target slot, then replay
//! one page at a time. The opposite slot remains the immutable delta base.
use super::*;
use std::io::{BufReader, Seek, SeekFrom};

impl Store {
    pub(super) fn replay(&mut self, path: &Path) -> Result<bool> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        ensure!(len <= (MAX + PAGE) as u64, "BUFFER_LIMIT");
        if len < 12 {
            return Ok(false);
        }
        file.seek(SeekFrom::End(-12))?;
        let mut trailer = [0; 12];
        file.read_exact(&mut trailer)?;
        if &trailer[4..] != b"COMMIT01" {
            return Ok(false);
        }
        let bytes = len as usize - 12;
        ensure!(bytes >= PAGE && bytes.is_multiple_of(PAGE), "CORRUPT_WAL");
        file.rewind()?;
        let mut input = BufReader::with_capacity(PAGE * 32, file);
        let mut first = [0; PAGE];
        input.read_exact(&mut first)?;
        let diff = delta::delta(&first);
        let seq = number(&first, 24);
        ensure!(
            seq > 0 && (self.generation == seq || self.generation.checked_add(1) == Some(seq)),
            "WAL_GAP"
        );
        let count = if diff {
            let (_, n) = delta::checked_header(&first, self.id, self.generation)?;
            ensure!(
                number(&first, 48) == (bytes / PAGE - 1) as u64,
                "CORRUPT_DELTA"
            );
            n
        } else {
            bytes / PAGE
        };
        let mut crc = crc32fast::Hasher::new();
        crc.update(&first);
        let mut buf = [0; PAGE];
        for _ in 1..bytes / PAGE {
            input.read_exact(&mut buf)?;
            crc.update(&buf)
        }
        ensure!(crc.finalize().to_le_bytes() == trailer[..4], "CORRUPT_WAL");
        let base_path = self.root.join(format!("data{}", (seq - 1) % 2));
        let dst = self.root.join(format!("data{}", seq % 2));
        let id = self.id;
        for validate in [true, false] {
            input.seek(SeekFrom::Start(if diff { PAGE as u64 } else { 0 }))?;
            let mut base = if diff {
                Some(BufReader::new(File::open(&base_path)?))
            } else {
                None
            };
            let mut remaining = if diff { bytes / PAGE - 1 } else { 0 };
            let mut change = [0; PAGE];
            if remaining > 0 {
                input.read_exact(&mut change)?
            }
            let mut sum = crc32fast::Hasher::new();
            let mut last = None;
            let mut fill = |i: usize, p: &mut [u8; PAGE]| -> Result<()> {
                if let Some(source) = &mut base {
                    if remaining > 0 && number(&change, 32) == i as u64 {
                        p.copy_from_slice(&change);
                        remaining -= 1;
                        if remaining > 0 {
                            input.read_exact(&mut change)?
                        }
                        source.seek_relative(PAGE as i64)?;
                    } else {
                        source.read_exact(p)?;
                        ensure!(valid(p) && number(p, 24) == seq - 1, "BAD_DELTA_BASE");
                        p[24..32].copy_from_slice(&seq.to_le_bytes());
                        seal(p);
                    }
                } else {
                    input.read_exact(p)?
                }
                sum.update(p);
                if validate {
                    let mut rows = Records::new();
                    decode_page(id, seq, i, p, &mut rows)?;
                    if let Some((k, _)) = rows.first_key_value() {
                        ensure!(
                            last.as_ref().is_none_or(|v: &String| v < k),
                            "BAD_KEY_ORDER"
                        );
                        last = rows.pop_last().map(|r| r.0);
                    }
                }
                Ok(())
            };
            if validate {
                for i in 0..count {
                    fill(i, &mut buf)?
                }
            } else {
                self.write_pages(&dst, count, fill)?
            }
            let expected = if diff { &first[56..60] } else { &trailer[..4] };
            ensure!(
                remaining == 0 && sum.finalize().to_le_bytes() == expected,
                "CORRUPT_WAL"
            );
        }
        drop(input);
        self.finish(seq, count as u64)?;
        Ok(true)
    }
}
