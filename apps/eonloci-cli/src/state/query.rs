use super::*;
use eonloci_core::{Indexed, Key, Plan, Stats, WindowScan, run_after};
use serde_json::{Value, json};
use std::{sync::atomic::AtomicBool, time::Instant};

pub struct Execution {
    pub snapshot: Snapshot,
    pub page: Page,
    pub stats: Stats,
    pub loaded: usize,
    pub metrics: Value,
    pub zoned: bool,
}

// Only prune by a region envelope when revisions cover the whole window.
// Otherwise even a spatially distant row can produce a REGION_GAP warning.
fn envelope(q: &QueryV1, s: &Snapshot) -> Option<Bounds> {
    let id = q.area.region_id.as_ref()?;
    let mut regions: Vec<_> = s
        .regions
        .iter()
        .filter(|r| {
            r.region_id == *id
                && r.valid_from < q.time.until
                && r.valid_until.is_none_or(|t| t > q.time.from)
        })
        .collect();
    regions.sort_by_key(|r| r.valid_from);
    let mut covered = q.time.from;
    let mut b = [180_f64, 90., -180., -90.];
    for r in regions {
        if r.valid_from > covered {
            return None;
        }
        covered = r.valid_until.unwrap_or(q.time.until);
        for p in r.geometry.iter().flatten().flatten() {
            for d in 0..2 {
                b[d] = b[d].min(p[d]);
                b[d + 2] = b[d + 2].max(p[d]);
            }
        }
    }
    (covered >= q.time.until).then_some(b)
}
fn select(z: &[Zone], q: &QueryV1) -> Plan {
    let hits = |p| z.iter().filter(|v| v.matches(q, p)).count();
    let n = hits(Plan::Both);
    if n == z.len() {
        Plan::Scan
    } else if n == hits(Plan::Time) {
        Plan::Time
    } else if n == hits(Plan::Space) {
        Plan::Space
    } else {
        Plan::Both
    }
}

impl Db {
    pub fn query(
        &mut self,
        q: &mut QueryV1,
        requested: Plan,
        auto: bool,
        offset: usize,
        after: Option<&Key>,
    ) -> Result<Execution> {
        let started = Instant::now();
        q.validate()?;
        self.allowed(&q.dataset_id)?;
        let v = q
            .version_id
            .get_or_insert_with(|| {
                self.dir
                    .current
                    .get(&q.dataset_id)
                    .cloned()
                    .unwrap_or_default()
            })
            .clone();
        ensure!(self.dir.published.contains(&v), "VERSION_GONE");
        let reads = self.store.pages_read;
        let hits = self.store.hits();
        let count = self
            .dir
            .counts
            .get(&v)
            .copied()
            .filter(|_| self.store.paged());
        if self.store.paged() {
            self.records.clear();
            self.fetch(&format!("snapshot/{v}"))?;
            if count.is_none() {
                self.fetch(&format!("obs/{v}"))?;
                if !matches!(requested, Plan::Scan) {
                    self.fetch(&format!("index/{v}"))?;
                }
            }
        }
        let s = self.get(&v)?;
        ensure!(s.manifest.dataset_id == q.dataset_id, "VERSION_GONE");
        let metadata_us = started.elapsed().as_micros();
        let mut plan = requested;
        let width = self.width(&v)?;
        let mut index_bytes = 0;
        let mut skipped_groups = 0;
        let mut blocks = 0;
        let mut selected = 0;
        let mut planning_us = 0;
        let mut fallback = None;
        let (page, stats, loaded) = if let Some(n) = count {
            let planning = Instant::now();
            let mut intervals = vec![];
            let mut filter = q.clone();
            if filter.area.bbox.is_none() {
                filter.area.bbox = envelope(q, &s);
            }
            if !matches!(plan, Plan::Scan) || auto {
                let k = format!("zones/{v}");
                self.fetch(&k)?;
                let bytes = blob(&self.records, &k)?;
                index_bytes = bytes.len();
                let zones: Vec<Zone> = serde_json::from_slice(&bytes)?;
                blocks = zones.len();
                ensure!(blocks == n.div_ceil(width), "BAD_ZONES");
                if auto {
                    plan = select(&zones, &filter)
                }
                let mut i = 0;
                while i < blocks {
                    // Time ordering lets a group reject sixteen blocks using only its endpoints.
                    if matches!(plan, Plan::Time | Plan::Both) && i.is_multiple_of(16) {
                        let end = (i + 16).min(blocks);
                        if zones[i].0 >= filter.time.until || zones[end - 1].1 < filter.time.from {
                            i = end;
                            skipped_groups += 1;
                            continue;
                        }
                    }
                    if !zones[i].matches(&filter, plan) {
                        i += 1;
                        continue;
                    }
                    let start = i;
                    while i < blocks && zones[i].matches(&filter, plan) {
                        i += 1
                    }
                    selected += i - start;
                    intervals.push((start * width, n.min(i * width)));
                }
            } else {
                blocks = n.div_ceil(width);
                selected = blocks;
                intervals.push((0, n));
            }
            let mut scan = WindowScan::new(&s, q, offset, after)?;
            planning_us = planning.elapsed().as_micros();
            let mut loaded = 0;
            for (lo, hi) in intervals {
                let mut next = lo;
                self.store.visit(
                    &format!("obs/{v}/{lo:010}"),
                    &format!("obs/{v}/{hi:010}"),
                    |key, r| {
                        ensure!(key == format!("obs/{v}/{next:010}"), "BAD_COUNT");
                        next += 1;
                        scan.push(&Self::decode_row(&s, &r)?);
                        Ok(())
                    },
                )?;
                ensure!(next == hi, "BAD_COUNT");
                loaded += hi - lo;
            }
            let (p, st) = scan.finish(n, plan, planning_us)?;
            (p, st, loaded)
        } else {
            let cancel = AtomicBool::new(false);
            let (p, st) = if !matches!(plan, Plan::Scan)
                && let Some(ix) = self.index(&s)
            {
                run_after(&Indexed(&s, &ix), q, offset, after, plan, &cancel)?
            } else {
                run_after(&s, q, offset, after, Plan::Scan, &cancel)?
            };
            if !matches!(plan, Plan::Scan) && matches!(st.plan, Plan::Scan) {
                fallback = Some("index_unavailable");
            }
            (p, st, s.observations.len())
        };
        let misses = self.store.pages_read - reads;
        let elapsed = started.elapsed().as_micros();
        let zoned = count.is_some() && !matches!(plan, Plan::Scan);
        let metrics = json!({"requested":if auto{json!("auto")}else{json!(requested)},"actual":stats.plan,"fallback":fallback,
            "block_rows":width,"summary_bytes":index_bytes,"groups_skipped":skipped_groups,"blocks":blocks,"selected_blocks":selected,"metadata_us":metadata_us,"planning_us":planning_us,
            "read_decode_other_us":elapsed.saturating_sub(metadata_us+stats.micros),"query_us":elapsed,
            "page_loads":misses,"logical_pages":misses+self.store.hits()-hits,
            "row_buffer_bound":q.limit+if after.is_some(){0}else{offset},
            "pagination":if after.is_some(){"keyset"}else if offset>0{"legacy_offset"}else{"first"}});
        Ok(Execution {
            snapshot: s,
            page,
            stats,
            loaded,
            metrics,
            zoned,
        })
    }
}
