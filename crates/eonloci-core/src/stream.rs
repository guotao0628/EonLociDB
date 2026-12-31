//! Single-pass exact aggregation with bounded ordered output.
use super::*;
use std::{collections::BTreeMap, time::Instant};

pub type Key = (Time, String, String);
pub fn row_key(r: &Row) -> Key {
    (
        r.observed_at,
        r.station_id.clone(),
        r.observation_id.clone(),
    )
}

pub struct WindowScan<'a> {
    q: &'a QueryV1,
    version: String,
    threshold: i64,
    regions: Vec<(&'a Region, MultiPolygon)>,
    after: Option<&'a Key>,
    skip: usize,
    keep: usize,
    matches: BTreeMap<Key, Row>,
    eligible: usize,
    matched: usize,
    missing: usize,
    candidates: usize,
    warnings: BTreeSet<String>,
    predicate: std::time::Duration,
    order: std::time::Duration,
}
impl<'a> WindowScan<'a> {
    pub fn new(
        s: &'a Snapshot,
        q: &'a QueryV1,
        offset: usize,
        after: Option<&'a Key>,
    ) -> Result<Self> {
        let threshold = q.validate()?;
        ensure!(
            s.manifest.dataset_id == q.dataset_id
                && q.version_id
                    .as_ref()
                    .is_none_or(|id| id == &s.manifest.version_id),
            "VERSION_GONE"
        );
        let mut regions = vec![];
        if let Some(id) = &q.area.region_id {
            for r in &s.regions {
                if &r.region_id == id {
                    regions.push((r, polygon(&r.geometry)?));
                }
            }
            ensure!(!regions.is_empty(), "UNKNOWN_REGION");
        }
        let skip = if after.is_some() { 0 } else { offset };
        Ok(Self {
            q,
            version: s.manifest.version_id.clone(),
            threshold,
            regions,
            after,
            skip,
            keep: skip.saturating_add(q.limit),
            matches: BTreeMap::new(),
            eligible: 0,
            matched: 0,
            missing: 0,
            candidates: 0,
            warnings: BTreeSet::new(),
            predicate: Default::default(),
            order: Default::default(),
        })
    }
    fn filter(&mut self, r: &ReadingV1) -> Option<(i64, Option<String>)> {
        let t = r.observed_at;
        if t < self.q.time.from || t + std::time::Duration::from_secs(3600) > self.q.time.until {
            return None;
        }
        let mut revision = None;
        if let Some(b) = self.q.area.bbox {
            if !contains(b, r.point) {
                return None;
            }
        } else {
            let Some((reg, shape)) = self
                .regions
                .iter()
                .find(|(g, _)| g.valid_from <= t && g.valid_until.is_none_or(|end| t < end))
            else {
                self.warnings.insert("REGION_GAP".into());
                return None;
            };
            if !shape.intersects(&geo::Point::new(r.point[0], r.point[1])) {
                return None;
            }
            revision = Some(reg.revision.clone());
        }
        match r.rain_milli {
            None => {
                self.missing += 1;
                None
            }
            Some(mm) if mm > self.threshold => Some((mm, revision)),
            _ => None,
        }
    }
    pub fn push(&mut self, r: &ReadingV1) {
        self.candidates += 1;
        let t = Instant::now();
        let hit = self.filter(r);
        self.predicate += t.elapsed();
        let Some((mm, revision)) = hit else { return };
        self.matched += 1;
        let t = Instant::now();
        let pos = (r.observed_at, &r.station_id, &r.observation_id);
        if self.after.is_none_or(|k| pos > (k.0, &k.1, &k.2)) {
            self.eligible += 1;
            if self.matches.len() < self.keep
                || self
                    .matches
                    .last_key_value()
                    .is_some_and(|(k, _)| pos < (k.0, &k.1, &k.2))
            {
                let row = Row {
                    station_id: r.station_id.clone(),
                    observation_id: r.observation_id.clone(),
                    observed_at: r.observed_at,
                    period_end: r.observed_at + std::time::Duration::from_secs(3600),
                    rain_mm: mm as f64 / 1000.,
                    source_id: r.source_id.clone(),
                    source_row: r.source_row,
                    point: r.point,
                    region_revision: revision,
                };
                if self.matches.len() == self.keep {
                    self.matches.pop_last();
                }
                self.matches.insert(row_key(&row), row);
            }
        }
        self.order += t.elapsed();
    }
    pub fn finish(self, input: usize, plan: Plan, access_us: u128) -> Result<(Page, Stats)> {
        ensure!(self.skip <= self.eligible, "INVALID_CURSOR");
        let t = Instant::now();
        let page = Page {
            schema: "eonloci.result.v1".into(),
            dataset_id: self.q.dataset_id.clone(),
            version_id: self.version,
            rows: self.matches.into_values().skip(self.skip).collect(),
            units: "mm".into(),
            missing_in_scope: self.missing,
            truncated: self.eligible > self.keep,
            warnings: self.warnings.into_iter().collect(),
            mode: "exact".into(),
        };
        let predicate_us = self.predicate.as_micros();
        let order_us = (self.order + t.elapsed()).as_micros();
        Ok((
            page,
            Stats {
                plan,
                input,
                candidates: self.candidates,
                matched: self.matched,
                access_us,
                predicate_us,
                order_us,
                micros: access_us + predicate_us + order_us,
            },
        ))
    }
}
