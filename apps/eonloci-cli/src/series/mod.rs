//! Local series format. A head switch publishes a set of immutable segments.
use anyhow::{Context, Result, bail, ensure};
use chrono::DateTime;
use eonloci_engine::Role;
use eonloci_engine::{Store, sync_dir};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
mod query;
mod raster;
mod service;
pub use query::*;
pub use raster::*;
pub use service::*;
const BLOCK: usize = 25000;
const MAX: usize = 32 * 1024 * 1024;
fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn valid(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control)
}
fn time(s: &str) -> Result<i64> {
    let t = DateTime::parse_from_rfc3339(s)?;
    ensure!(t.timestamp_subsec_nanos() == 0, "SECOND_PRECISION_REQUIRED");
    Ok(t.timestamp())
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    Rain,
    Temperature,
    Flow,
}
impl Metric {
    pub fn unit(self) -> &'static str {
        match self {
            Self::Rain => "mm",
            Self::Temperature => "degC",
            Self::Flow => "m3/s",
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub dataset: String,
    pub source: String,
    pub station: String,
    pub at: String,
    pub seconds: u32,
    pub metric: Metric,
    pub unit: String,
    pub point: [f64; 2],
    pub value: Option<f64>,
    pub quality: u8,
    #[serde(default)]
    pub schema: u8,
}
impl Observation {
    fn check(&self) -> Result<i64> {
        ensure!(
            self.schema <= 1 && valid(&self.dataset) && valid(&self.station) && valid(&self.source),
            "INVALID_SCHEMA"
        );
        ensure!(
            self.unit == self.metric.unit()
                && (self.metric == Metric::Rain) == (self.seconds > 0)
                && self.seconds <= 31536000,
            "UNIT_OR_PERIOD"
        );
        ensure!(
            self.quality <= 2
                && self
                    .value
                    .is_none_or(|v| v.is_finite() && (self.metric != Metric::Rain || v >= 0.)),
            "BAD_VALUE"
        );
        ensure!(
            bounds([self.point[0], self.point[1], self.point[0], self.point[1]]),
            "BAD_POINT"
        );
        time(&self.at)
    }
}
fn bounds([x, y, r, t]: [f64; 4]) -> bool {
    x >= -180. && x <= r && r <= 180. && y >= -90. && y <= t && t <= 90.
}
fn inside([x, y, r, t]: [f64; 4], [a, b]: [f64; 2]) -> bool {
    x <= a && a <= r && y <= b && b <= t
}
#[derive(Clone, Serialize, Deserialize)]
struct Block {
    dataset: String,
    id: String,
    n: usize,
    min: i64,
    max: i64,
    area: [f64; 4],
}
#[derive(Clone, Default, Serialize, Deserialize)]
struct Head {
    previous: Option<String>,
    version: u64,
    blocks: Vec<Block>,
    #[serde(default)]
    grids: BTreeMap<String, String>,
}
fn object(root: &Path, id: &str) -> Result<Vec<u8>> {
    ensure!(
        id.len() == 64 && id.bytes().all(|c| c.is_ascii_hexdigit()),
        "BAD_ID"
    );
    let path = root.join(format!("{id}.eon3"));
    ensure!(
        path.symlink_metadata()?.is_file() && path.metadata()?.len() <= MAX as u64,
        "BAD_OBJECT"
    );
    let data = fs::read(path)?;
    ensure!(hash(&data) == id, "CORRUPT_OBJECT");
    Ok(data)
}
fn put(root: &Path, data: &[u8]) -> Result<String> {
    ensure!(data.len() <= MAX, "OBJECT_LIMIT");
    let id = hash(data);
    let path = root.join(format!("{id}.eon3"));
    if path.try_exists()? {
        object(root, &id)?;
    } else {
        let mut temp = tempfile::NamedTempFile::new_in(root)?;
        temp.write_all(data)?;
        temp.as_file().sync_all()?;
        temp.persist_noclobber(path)?;
    }
    Ok(id)
}
fn current(root: &Path) -> Result<Head> {
    let path = root.join("series.head");
    if !path.try_exists()? {
        return Ok(Head::default());
    }
    let id = fs::read_to_string(path)?;
    Ok(serde_json::from_slice(&object(root, &id)?)?)
}
fn publish(root: &Path, mut h: Head) -> Result<Value> {
    if h.version > 0 {
        h.previous = Some(fs::read_to_string(root.join("series.head"))?);
    }
    h.version = h.version.checked_add(1).context("VERSION_LIMIT")?;
    let id = put(root, &serde_json::to_vec(&h)?)?;
    sync_dir(root)?;
    let mut tmp = tempfile::NamedTempFile::new_in(root)?;
    tmp.write_all(id.as_bytes())?;
    tmp.as_file().sync_all()?;
    if cfg!(debug_assertions) && std::env::var("EON_TEST_CRASH").as_deref() == Ok("series") {
        std::process::exit(86)
    }
    tmp.persist(root.join("series.head"))?;
    sync_dir(root)?;
    Ok(summary(&h))
}
fn summary(h: &Head) -> Value {
    json!({"version":h.version,"blocks":h.blocks.len(),"rows":h.blocks.iter().map(|b|b.n).sum::<usize>(),"grids":h.grids.keys().collect::<Vec<_>>()})
}
fn flush(root: &Path, h: &mut Head, buf: &mut Vec<Observation>) -> Result<()> {
    if buf.is_empty() {
        return Ok(());
    }
    let mut b = Block {
        id: String::new(),
        dataset: buf[0].dataset.clone(),
        n: buf.len(),
        min: i64::MAX,
        max: i64::MIN,
        area: [180., 90., -180., -90.],
    };
    for row in buf.iter() {
        let t = row.check()?;
        b.min = b.min.min(t);
        b.max = b.max.max(t);
        for i in 0..2 {
            b.area[i] = b.area[i].min(row.point[i]);
            b.area[i + 2] = b.area[i + 2].max(row.point[i]);
        }
    }
    let bytes = serde_json::to_vec(buf)?;
    if bytes.len() > MAX && buf.len() > 1 {
        let mut tail = buf.split_off(buf.len() / 2);
        flush(root, h, buf)?;
        return flush(root, h, &mut tail);
    }
    b.id = put(root, &bytes)?;
    h.blocks.push(b);
    buf.clear();
    Ok(())
}
fn append(root: &Path, mut h: Head, p: &Path) -> Result<Value> {
    let mut buf = Vec::new();
    let mut reader = BufReader::new(File::open(p)?);
    let mut line = Vec::new();
    loop {
        line.clear();
        if std::io::Read::take(&mut reader, 8193).read_until(b'\n', &mut line)? == 0 {
            break;
        }
        ensure!(line.len() <= 8192, "ROW_LIMIT");
        let mut row: Observation = serde_json::from_slice(&line)?;
        row.check()?;
        row.schema = 1;
        if buf
            .last()
            .is_some_and(|x: &Observation| x.dataset != row.dataset)
        {
            flush(root, &mut h, &mut buf)?;
        }
        buf.push(row);
        if buf.len() == BLOCK {
            flush(root, &mut h, &mut buf)?
        }
    }
    flush(root, &mut h, &mut buf)?;
    publish(root, h)
}
fn rows(root: &Path, b: &Block) -> Result<Vec<Observation>> {
    let v: Vec<Observation> = serde_json::from_slice(&object(root, &b.id)?)?;
    ensure!(v.len() == b.n, "SIZE_MISMATCH");
    Ok(v)
}
fn rebuild(root: &Path, h: Head, compact: bool) -> Result<Value> {
    let mut next = Head {
        blocks: vec![],
        ..h.clone()
    };
    let mut buf = Vec::new();
    for block in &h.blocks {
        for r in rows(root, block)? {
            if buf
                .last()
                .is_some_and(|x: &Observation| x.dataset != r.dataset)
            {
                flush(root, &mut next, &mut buf)?;
            }
            buf.push(r);
            if buf.len() == BLOCK {
                flush(root, &mut next, &mut buf)?
            }
        }
        if !compact {
            flush(root, &mut next, &mut buf)?
        }
    }
    flush(root, &mut next, &mut buf)?;
    publish(root, next)
}
fn load<T: serde::de::DeserializeOwned>(p: &str) -> Result<T> {
    Ok(serde_json::from_slice(&eonloci_connect::load(Path::new(
        p,
    ))?)?)
}
pub fn command(db: &Path, args: &[String]) -> Result<Value> {
    let a: Vec<_> = args.iter().map(String::as_str).collect();
    if a == ["help"] {
        return Ok(
            json!({"series":"append JSONL | info | rebuild | compact | query JSON | verify RESULT | explain JSON | ask TEXT JSON | export JSON FILE | grid NAME JSON | compare FIRST LAST TILE | checkpoint DIR | recover DEST UNIX_NS"}),
        );
    }
    if let ["recover", dest, at] = a.as_slice() {
        return Ok(json!({"point":Store::recover_point(db,Path::new(dest),at.parse()?)?}));
    }
    let (store, _) = Store::open_mode(db, Role::Admin, true)?;
    ensure!(!store.degraded && !store.check_manifest()?, "READ_ONLY");
    let h = current(db)?;
    match a.as_slice() {
        ["verify", p] => replay(db, &h, &load(p)?),
        ["info"] => Ok(summary(&h)),
        ["append", p] => append(db, h, Path::new(p)),
        ["rebuild"] | ["compact"] => rebuild(db, h, a[0] == "compact"),
        ["query", p] => execute(db, &h, &load(p)?, &AtomicBool::new(false), None),
        ["explain", p] => estimate(&h, &load(p)?),
        ["ask", text, p] => execute(
            db,
            &h,
            &question(text, load(p)?)?,
            &AtomicBool::new(false),
            None,
        ),
        ["export", p, out] => export(db, &h, &load(p)?, Path::new(out)),
        ["grid", name, p] => add_grid(db, h, name, load(p)?),
        ["compare", first, last, tile] => compare(db, &h, first, last, tile.parse()?),
        ["checkpoint", dir] => {
            let (point, objects, bytes) = store.save_point(Path::new(dir))?;
            Ok(json!({"point":point,"objects":objects,"bytes":bytes}))
        }
        _ => bail!("BAD_SERIES_COMMAND"),
    }
}
