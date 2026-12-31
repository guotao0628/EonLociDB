//! Bounded sort buffers and anonymous spill files. Source row breaks every tie.
use super::*;
use std::{
    cmp::Ordering,
    io::{BufReader, BufWriter, Seek, Write},
};
const FAN: usize = 24;

fn compare(a: &ReadingV1, b: &ReadingV1, cluster: bool) -> Ordering {
    a.observed_at
        .cmp(&b.observed_at)
        .then_with(|| {
            if cluster {
                a.point[0]
                    .total_cmp(&b.point[0])
                    .then(a.point[1].total_cmp(&b.point[1]))
            } else {
                Ordering::Equal
            }
        })
        .then(a.source_row.cmp(&b.source_row))
}
fn write(out: &mut impl Write, row: &ReadingV1) -> Result<()> {
    serde_json::to_writer(&mut *out, row)?;
    out.write_all(b"\n")?;
    Ok(())
}
fn merge(
    files: Vec<File>,
    cluster: bool,
    mut consume: impl FnMut(ReadingV1) -> Result<()>,
) -> Result<()> {
    let mut streams = files
        .into_iter()
        .map(|f| serde_json::Deserializer::from_reader(BufReader::new(f)).into_iter::<ReadingV1>())
        .collect::<Vec<_>>();
    let mut heads: Vec<_> = streams
        .iter_mut()
        .map(|s| s.next().transpose())
        .collect::<std::result::Result<_, _>>()?;
    while let Some((i, _)) = heads
        .iter()
        .enumerate()
        .filter_map(|(i, r)| r.as_ref().map(|x| (i, x)))
        .min_by(|a, b| compare(a.1, b.1, cluster))
    {
        consume(heads[i].take().context("MISSING_ROW")?)?;
        heads[i] = streams[i].next().transpose()?;
    }
    Ok(())
}
pub struct Runs {
    buffer: Vec<ReadingV1>,
    files: Vec<File>,
    limit: usize,
    cluster: bool,
    pub count: usize,
    pub spill_bytes: u64,
}
impl Runs {
    pub fn new() -> Result<Self> {
        let limit = budget("EONLOCI_SORT_ROWS", 65536)? as usize;
        let cluster = match std::env::var("EONLOCI_LAYOUT").as_deref() {
            Ok("spatial") => true,
            Ok("time") | Err(_) => false,
            _ => anyhow::bail!("INVALID_LAYOUT"),
        };
        Ok(Self {
            limit,
            cluster,
            buffer: vec![],
            files: vec![],
            count: 0,
            spill_bytes: 0,
        })
    }
    fn spill(&mut self) -> Result<()> {
        self.buffer
            .sort_unstable_by(|a, b| compare(a, b, self.cluster));
        let mut file = tempfile::tempfile()?;
        {
            let mut out = BufWriter::new(&mut file);
            for row in self.buffer.drain(..) {
                write(&mut out, &row)?
            }
            out.flush()?;
        }
        self.spill_bytes += file.metadata()?.len();
        file.rewind()?;
        self.files.push(file);
        if self.files.len() == FAN {
            let mut combined = tempfile::tempfile()?;
            {
                let mut out = BufWriter::new(&mut combined);
                merge(std::mem::take(&mut self.files), self.cluster, |r| {
                    write(&mut out, &r)
                })?;
                out.flush()?;
            }
            self.spill_bytes += combined.metadata()?.len();
            combined.rewind()?;
            self.files.push(combined)
        }
        Ok(())
    }
    pub(super) fn push(&mut self, r: ReadingV1) -> Result<()> {
        if self.buffer.len() == self.limit {
            self.spill()?
        }
        self.buffer.push(r);
        self.count += 1;
        Ok(())
    }
    pub fn finish(mut self, mut consume: impl FnMut(ReadingV1) -> Result<()>) -> Result<u64> {
        if self.files.is_empty() {
            self.buffer
                .sort_unstable_by(|a, b| compare(a, b, self.cluster));
            for r in self.buffer {
                consume(r)?
            }
        } else {
            self.spill()?;
            merge(self.files, self.cluster, consume)?;
        }
        Ok(self.spill_bytes)
    }
}
