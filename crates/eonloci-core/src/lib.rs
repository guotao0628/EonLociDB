use anyhow::{Context, Result, bail, ensure};
use eonloci_domain::model::*;
use geo::{Intersects, LineString, MultiPolygon, Polygon, Validation};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
pub mod index;
mod stream;
use index::Indexes;
pub use stream::{Key, WindowScan, row_key};
pub fn polygon(s: &Shape) -> Result<MultiPolygon> {
    ensure!(!s.is_empty(), "EMPTY_AREA");
    let mut parts = vec![];
    for part in s {
        let mut rings = vec![];
        for ring in part {
            ensure!(
                (4..=10000).contains(&ring.len()) && ring.first() == ring.last(),
                "INVALID_RING"
            );
            for &p in ring {
                check_point(p)?
            }
            ensure!(
                ring.windows(2).all(|v| (v[0][0] - v[1][0]).abs() <= 180.),
                "DATE_LINE"
            );
            rings.push(LineString::from(ring.clone()));
        }
        ensure!(!rings.is_empty(), "INVALID_POLYGON");
        let outer = rings.remove(0);
        parts.push(Polygon::new(outer, rings));
    }
    let shape = MultiPolygon(parts);
    ensure!(shape.is_valid(), "INVALID_GEOMETRY");
    Ok(shape)
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Plan {
    Scan,
    Time,
    Space,
    Both,
}
#[derive(Debug, Serialize)]
pub struct Stats {
    pub plan: Plan,
    pub input: usize,
    pub candidates: usize,
    pub matched: usize,
    pub micros: u128,
    pub access_us: u128,
    pub predicate_us: u128,
    pub order_us: u128,
}
pub trait Source {
    fn snapshot(&self) -> &Snapshot;
    fn indexes(&self) -> Option<&Indexes> {
        None
    }
}
impl Source for Snapshot {
    fn snapshot(&self) -> &Snapshot {
        self
    }
}
pub struct Indexed<'a>(pub &'a Snapshot, pub &'a Indexes);
impl Source for Indexed<'_> {
    fn snapshot(&self) -> &Snapshot {
        self.0
    }
    fn indexes(&self) -> Option<&Indexes> {
        Some(self.1)
    }
}
pub fn run(
    src: &impl Source,
    q: &QueryV1,
    offset: usize,
    plan: Plan,
    cancel: &AtomicBool,
) -> Result<(Page, Stats)> {
    run_after(src, q, offset, None, plan, cancel)
}
pub fn run_after(
    src: &impl Source,
    q: &QueryV1,
    offset: usize,
    after: Option<&Key>,
    plan: Plan,
    cancel: &AtomicBool,
) -> Result<(Page, Stats)> {
    let start = std::time::Instant::now();
    let data = src.snapshot();
    let mut scan = WindowScan::new(data, q, offset, after)?;
    let n = data.observations.len();
    let plan = if src.indexes().is_none_or(|i| !i.valid_for(data)) {
        Plan::Scan
    } else {
        plan
    };
    let ids = match (plan, src.indexes()) {
        (Plan::Scan, _) | (_, None) => None,
        (_, Some(ix)) => Some(ix.candidates(q, plan)),
    };
    let access = start.elapsed().as_micros();
    for pos in 0..ids.as_ref().map_or(n, Vec::len) {
        if pos % 256 == 0 {
            ensure!(!cancel.load(Ordering::Relaxed), "CANCELLED");
        }
        scan.push(&data.observations[ids.as_ref().map_or(pos, |v| v[pos])]);
    }
    scan.finish(n, plan, access)
}
pub const SELECT: &str = "SELECT * FROM observations WHERE dataset_id = $1 AND version_id = $2 AND bbox($3) AND observed_at >= $4 AND period_end <= $5 AND rain_mm > $6 ORDER BY observed_at, station_id, observation_id LIMIT $7";
/// Parse the P0 SELECT grammar. All seven placeholders are mandatory and typed.
/// The WHERE clauses may be reordered, never omitted.
pub fn bind(sql: &str, args: &str) -> Result<(QueryV1, Vec<String>)> {
    let (q, fields, _) = bind_with_semantics(sql, args)?;
    Ok((q, fields))
}
pub fn bind_with_semantics(sql: &str, args: &str) -> Result<(QueryV1, Vec<String>, bool)> {
    ensure!(
        sql.len() <= 4096 && sql.is_ascii() && !sql.contains(';'),
        "UNSUPPORTED_SQL"
    );
    let mut tokens = Vec::new();
    let mut cur = String::new();
    for ch in sql.chars().chain([' ']) {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '$' {
            cur.push(ch.to_ascii_lowercase());
            continue;
        }
        if !cur.is_empty() {
            tokens.push(std::mem::take(&mut cur));
        }
        if !ch.is_whitespace() {
            ensure!(",=><()*".contains(ch), "UNSUPPORTED_SQL");
            tokens.push(ch.to_string());
        }
    }
    let mut it = tokens.iter().map(String::as_str).peekable();
    ensure!(it.next() == Some("select"), "UNSUPPORTED_SQL");
    let mut fields = Vec::new();
    if it.next_if_eq(&"*").is_none() {
        loop {
            let name = it.next().context("UNSUPPORTED_SQL")?;
            ensure!(
                matches!(
                    name,
                    "station_id"
                        | "observation_id"
                        | "observed_at"
                        | "period_end"
                        | "rain_mm"
                        | "source_id"
                        | "source_row"
                        | "point"
                        | "region_revision"
                ) && !fields.iter().any(|s| s == name),
                "UNSUPPORTED_SQL"
            );
            fields.push(name.to_owned());
            if it.next_if_eq(&",").is_none() {
                break;
            }
        }
    }
    for word in ["from", "observations", "where"] {
        ensure!(it.next() == Some(word), "UNSUPPORTED_SQL")
    }
    let mut legacy = false;
    let mut seen = BTreeSet::new();
    loop {
        let mut clause = vec![];
        while it.peek().is_some_and(|t| *t != "and" && *t != "order") {
            clause.push(it.next().unwrap());
        }
        let key = match clause.as_slice() {
            ["dataset_id", "=", "$1"] => 1,
            ["version_id", "=", "$2"] => 2,
            ["bbox", "(", "$3", ")"] => 3,
            ["observed_at", ">", "=", "$4"] => 4,
            ["observed_at", "<", "$5"] => {
                legacy = true;
                5
            }
            ["period_end", "<", "=", "$5"] => 5,
            ["rain_mm", ">", "$6"] => 6,
            _ => bail!("UNSUPPORTED_SQL"),
        };
        ensure!(seen.insert(key), "UNSUPPORTED_SQL");
        if it.next_if_eq(&"and").is_none() {
            break;
        }
    }
    ensure!(
        seen.len() == 6
            && it.eq([
                "order",
                "by",
                "observed_at",
                ",",
                "station_id",
                ",",
                "observation_id",
                "limit",
                "$7"
            ]),
        "UNSUPPORTED_SQL"
    );
    let (dataset_id, version_id, bbox, from, until, value, limit): (
        String,
        String,
        Bounds,
        Time,
        Time,
        serde_json::Number,
        usize,
    ) = serde_json::from_str(args).context("BIND_TYPE")?;
    let q = QueryV1 {
        schema: "eonloci.query.v1".into(),
        dataset_id,
        version_id: Some(version_id),
        area: Area {
            bbox: Some(bbox),
            srid: 4326,
            region_id: None,
        },
        time: Window { from, until },
        filter: Filter {
            field: "rain_mm".into(),
            op: "gt".into(),
            value,
        },
        period_seconds: 3600,
        limit,
    };
    q.validate()?;
    Ok((q, fields, legacy))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn topology() {
        let outer = vec![[0., 0.], [3., 0.], [3., 3.], [0., 3.], [0., 0.]];
        let hole = vec![[1., 1.], [2., 1.], [2., 2.], [1., 2.], [1., 1.]];
        let p = polygon(&vec![vec![outer, hole]]).unwrap();
        assert!(!p.intersects(&geo::Point::new(1.5, 1.5)));
        assert!(p.intersects(&geo::Point::new(2., 1.5)));
        assert!(
            polygon(&vec![vec![vec![
                [0., 0.],
                [2., 2.],
                [0., 2.],
                [2., 0.],
                [0., 0.]
            ]]])
            .is_err()
        );
    }
}
