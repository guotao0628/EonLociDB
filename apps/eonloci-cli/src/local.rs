//! Shared, versioned local operations. The session owns the exclusive database lock.
use super::*;
use eonloci_engine::Store;
use serde_json::{Value, json};
pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");
/// A portable SELECT and its positional parameters. No free-form command execution.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Statement {
    pub sql: String,
    pub params: Vec<Value>,
}
impl Statement {
    pub fn read(path: &Path) -> Result<Self> {
        use std::io::Read;
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take(65537)
            .read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= 65536, "STATEMENT_TOO_LARGE");
        Ok(serde_json::from_slice(&bytes)?)
    }
    pub fn bind(&self) -> Result<(QueryV1, Vec<String>, bool)> {
        eonloci_core::bind_with_semantics(&self.sql, &serde_json::to_string(&self.params)?)
    }
}

/// Preserve legacy full-page digests while hashing projected JSON for explicit columns.
pub fn project(page: &Page, fields: &[String]) -> Result<(Value, String)> {
    let mut value = serde_json::to_value(page)?;
    let digest = if fields.is_empty() {
        hash(page)?
    } else {
        for row in value["rows"].as_array_mut().context("INVALID_ROWS")? {
            row.as_object_mut()
                .context("INVALID_ROW")?
                .retain(|k, _| fields.contains(k));
        }
        // Desktop dependencies may enable serde_json/preserve_order.
        // Match existing CLI receipts independently of feature unification.
        value.sort_all_objects();
        hash(&value)?
    };
    Ok((value, digest))
}
pub const COLUMNS: [(&str, &str, &str); 9] = [
    ("station_id", "text", ""),
    ("rain_mm", "float", "mm"),
    ("observed_at", "timestamp", "UTC"),
    ("period_end", "timestamp", "UTC"),
    ("observation_id", "text", ""),
    ("source_id", "text", ""),
    ("source_row", "integer", ""),
    ("point", "point", "EPSG:4326"),
    ("region_revision", "text?", ""),
];

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct Order {
    pub field: String,
    pub descending: bool,
}
impl Order {
    fn compare(&self, a: &Row, b: &Row) -> std::cmp::Ordering {
        let c = match self.field.as_str() {
            "rain_mm" => a.rain_mm.total_cmp(&b.rain_mm),
            "station_id" => a.station_id.cmp(&b.station_id),
            "observation_id" => a.observation_id.cmp(&b.observation_id),
            "period_end" => a.period_end.cmp(&b.period_end),
            "source_id" => a.source_id.cmp(&b.source_id),
            "source_row" => a.source_row.cmp(&b.source_row),
            "region_revision" => a.region_revision.cmp(&b.region_revision),
            "point" => a.point[0]
                .total_cmp(&b.point[0])
                .then_with(|| a.point[1].total_cmp(&b.point[1])),
            _ => a.observed_at.cmp(&b.observed_at),
        };
        (if self.descending { c.reverse() } else { c })
            .then_with(|| a.observation_id.cmp(&b.observation_id))
            .then_with(|| a.station_id.cmp(&b.station_id))
            .then_with(|| a.observed_at.cmp(&b.observed_at))
    }
}
pub struct ResultSet {
    pub order: Option<Order>,
    pub fields: Vec<String>,
    pub result: Value,
    pub png: Vec<u8>,
    pub receipt: String,
    pub digest: String,
}
impl Db {
    pub fn local(path: &Path, create: bool) -> Result<Self> {
        if create {
            Store::create(path)?;
        }
        let mut db = Self::open(path, Role::Admin, false)?;
        if create {
            db.migrate()?;
        }
        ensure!(db.dir.schema == 1, "MIGRATION_REQUIRED");
        Ok(db)
    }
    pub fn datasets(&mut self, query: Option<&QueryV1>) -> Result<Vec<Value>> {
        if let Some(q) = query {
            q.validate()?;
        }
        let mut items = vec![];
        for (dataset, v) in &self.dir.current.clone() {
            if self.allowed(dataset).is_err() || query.is_some_and(|q| q.dataset_id != *dataset) {
                continue;
            }
            let version = query.and_then(|q| q.version_id.as_ref()).unwrap_or(v);
            let (s, count) = self.metadata(version, true)?;
            ensure!(s.manifest.dataset_id == *dataset, "VERSION_GONE");
            let mut item = eonloci_catalog::describe(
                &s,
                query.and_then(|q| q.area.bbox),
                query.map(|q| &q.time),
            );
            item["observations"] = json!(count);
            items.push(item)
        }
        items.sort_by(|a, b| a["dataset_id"].as_str().cmp(&b["dataset_id"].as_str()));
        Ok(items)
    }
    pub fn directory(&mut self) -> Result<Value> {
        let datasets = self.datasets(None)?;
        let mut times = serde_json::Map::new();
        for item in &datasets {
            let id = item["version_id"].as_str().context("VERSION_GONE")?;
            times.insert(id.to_owned(), json!(self.observation_range(id)?));
        }
        Ok(
            json!({"columns":COLUMNS,"observed_range":times,"schema":"eonloci.directory.v1","generation":self.store.generation,"engine":ENGINE_VERSION,"datasets":datasets}),
        )
    }
    pub fn import_publish(&mut self, folder: &Path) -> Result<String> {
        let (s, _, _) = self.import(folder)?;
        let id = s.manifest.version_id;
        if self.dir.current.get(&s.manifest.dataset_id) != Some(&id) {
            ensure!(!self.dir.published.contains(&id), "VERSION_SWITCH_REQUIRED");
            self.publish(&id, false)?;
        }
        Ok(id)
    }
    pub fn mapped(&mut self, bytes: &[u8]) -> Result<ResultSet> {
        self.map_page(serde_json::from_slice(bytes)?, 0, None, vec![], None, None)
    }
    pub fn mapped_sql(&mut self, stmt: &Statement) -> Result<ResultSet> {
        let (q, fields, legacy) = stmt.bind()?;
        ensure!(!legacy, "USE_PERIOD_END");
        self.map_page(q, 0, None, fields, None, None)
    }

    pub fn mapped_next(&mut self, id: &str) -> Result<ResultSet> {
        let r = self.receipt(id, true)?;
        self.map_page(
            r.query,
            r.next.context("INVALID_CURSOR")?,
            Some(r.last.context("INVALID_CURSOR")?),
            r.fields,
            r.order,
            None,
        )
    }

    pub fn mapped_replay(&mut self, id: &str) -> Result<ResultSet> {
        let r = self.receipt(id, false)?;
        self.map_page(
            r.query,
            r.offset,
            r.after,
            r.fields,
            r.order,
            Some((id, &r.digest)),
        )
    }

    pub fn sorted(&mut self, id: &str, order: Order) -> Result<ResultSet> {
        let r = self.receipt(id, false)?;
        ensure!(
            r.fields.is_empty() || r.fields.contains(&order.field),
            "UNKNOWN_FIELD"
        );
        self.map_page(r.query, 0, None, r.fields, Some(order), None)
    }

    /// Bound the in-memory interactive sort. Normal keyset queries are unchanged.
    pub fn ordered(&mut self, q: &mut QueryV1, order: &Order, offset: usize) -> Result<Execution> {
        ensure!(COLUMNS.iter().any(|c| c.0 == order.field), "UNKNOWN_FIELD");
        q.validate()?;
        let mut scan = q.clone();
        scan.limit = 1000;
        let mut e = self.query(&mut scan, Plan::Both, true, 0, None)?;
        ensure!(e.stats.matched <= 10000, "SORT_LIMIT");
        q.version_id = scan.version_id.clone();
        let mut more = e.page.truncated;
        while more {
            let key = eonloci_core::row_key(e.page.rows.last().context("EMPTY_CURSOR")?);
            let next = self.query(&mut scan, Plan::Both, true, 0, Some(&key))?;
            ensure!(
                !next.page.rows.is_empty()
                    && e.page.rows.len() + next.page.rows.len() <= e.stats.matched,
                "INVALID_CURSOR"
            );
            more = next.page.truncated;
            e.page.rows.extend(next.page.rows);
        }
        ensure!(
            e.page.rows.len() == e.stats.matched && offset <= e.stats.matched,
            "INVALID_CURSOR"
        );
        e.page.rows.sort_unstable_by(|a, b| order.compare(a, b));
        e.page.truncated = offset + q.limit < e.stats.matched;
        e.page.rows = e.page.rows.into_iter().skip(offset).take(q.limit).collect();
        e.metrics["pagination"] = json!("sorted_offset");
        e.metrics["order"] = json!(order);
        e.metrics["scan_batches"] = json!(e.stats.matched.div_ceil(1000).max(1));
        e.metrics["row_buffer_bound"] = json!(10000);
        Ok(e)
    }
    fn map_page(
        &mut self,
        mut q: QueryV1,
        offset: usize,
        after: Option<Key>,
        fields: Vec<String>,
        order: Option<Order>,
        replay: Option<(&str, &str)>,
    ) -> Result<ResultSet> {
        let e = if let Some(o) = &order {
            self.ordered(&mut q, o, offset)?
        } else {
            self.query(&mut q, Plan::Both, false, offset, after.as_ref())?
        };
        let (result, digest) = project(&e.page, &fields)?;
        let png = eonloci_maps::render_page(&e.snapshot, &e.page, &q)?;
        let receipt = if let Some((id, expected)) = replay {
            ensure!(digest == expected, "REPLAY_MISMATCH");
            id.to_owned()
        } else {
            self.record_ordered(
                &e.page,
                q,
                offset,
                after,
                (fields.clone(), order.clone()),
                digest.clone(),
            )?
        };
        Ok(ResultSet {
            order,
            result,
            fields,
            png,
            receipt,
            digest,
        })
    }
    pub fn check_result(&mut self, id: &str) -> Result<String> {
        let mut r = self.receipt(id, false)?;
        let e = if let Some(o) = &r.order {
            self.ordered(&mut r.query, o, r.offset)?
        } else {
            self.query(&mut r.query, Plan::Both, false, r.offset, r.after.as_ref())?
        };
        ensure!(
            project(&e.page, &r.fields)?.1 == r.digest,
            "REPLAY_MISMATCH"
        );
        Ok(r.digest)
    }
}
