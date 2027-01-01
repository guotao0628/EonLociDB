use super::*;
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    pub dataset: String,
    pub metric: Metric,
    pub seconds: u32,
    pub from: String,
    pub until: String,
    pub area: [f64; 4],
    pub bucket: u32,
    pub budget: usize,
    #[serde(default)]
    pub zones: BTreeMap<String, [f64; 4]>,
    #[serde(default)]
    pub concept: Option<String>,
    #[serde(default)]
    pub version: Option<u64>,
}
pub fn question(text: &str, mut q: Query) -> Result<Query> {
    q.metric = match text.trim().to_lowercase().as_str() {
        "降雨" | "降雨量" | "rain" | "rainfall" | "precipitation" => Metric::Rain,
        "温度" | "气温" | "temperature" | "air temperature" => Metric::Temperature,
        "流量" | "水流量" | "flow" | "discharge" => Metric::Flow,
        _ => bail!("CLARIFY_METRIC"),
    };
    ensure!(
        (q.metric == Metric::Rain) == (q.seconds > 0),
        "CLARIFY_PERIOD"
    );
    Ok(q)
}
fn plan<'a>(h: &'a Head, q: &Query) -> Result<(i64, i64, Vec<&'a Block>, usize)> {
    let lo = time(&q.from)?;
    let hi = time(&q.until)?;
    ensure!(q.version.is_none_or(|v| v == h.version), "VERSION_CHANGED");
    ensure!(
        valid(&q.dataset)
            && lo < hi
            && bounds(q.area)
            && q.bucket > 0
            && q.budget > 0
            && q.budget <= 50_000_000
            && q.zones.len() <= 32
            && q.zones.iter().all(|(k, b)| valid(k) && bounds(*b)),
        "BAD_PLAN"
    );
    ensure!(
        (q.metric == Metric::Rain) == (q.seconds > 0) && q.seconds <= 31536000,
        "UNIT_OR_PERIOD"
    );
    if let Some(s) = &q.concept {
        ensure!(
            question(s, q.clone())?.metric == q.metric,
            "CONCEPT_MISMATCH"
        )
    }
    let [x, y, r, t] = q.area;
    let blocks: Vec<_> = h
        .blocks
        .iter()
        .filter(|b| {
            b.dataset == q.dataset
                && b.min < hi
                && b.max >= lo
                && b.area[0] <= r
                && x <= b.area[2]
                && b.area[1] <= t
                && y <= b.area[3]
        })
        .collect();
    let n = blocks.iter().map(|b| b.n).sum();
    Ok((lo, hi, blocks, n))
}
pub(super) fn estimate(h: &Head, q: &Query) -> Result<Value> {
    let (_, _, blocks, n) = plan(h, q)?;
    Ok(
        json!({"version":h.version,"candidate_rows":n,"blocks":blocks.len(),"within_budget":n<=q.budget,"steps":["time_bbox","dataset_metric_period","quality","zone_join","bucket"],"unit":q.metric.unit()}),
    )
}
#[derive(Default)]
struct Aggregate {
    n: u64,
    missing: u64,
    sum: f64,
    residual: f64,
    min: Option<f64>,
    max: Option<f64>,
}
impl Aggregate {
    fn add(&mut self, v: Option<f64>) -> Result<()> {
        if let Some(x) = v {
            self.n += 1;
            let y = x - self.residual;
            let t = self.sum + y;
            self.residual = (t - self.sum) - y;
            self.sum = t;
            ensure!(t.is_finite(), "NUMERIC_OVERFLOW");
            self.min = Some(self.min.map_or(x, |a| a.min(x)));
            self.max = Some(self.max.map_or(x, |a| a.max(x)));
        } else {
            self.missing += 1
        }
        Ok(())
    }
}
pub(super) fn execute(
    root: &Path,
    h: &Head,
    q: &Query,
    stop: &AtomicBool,
    mut out: Option<&mut dyn Write>,
) -> Result<Value> {
    let (lo, hi, blocks, n) = plan(h, q)?;
    ensure!(n <= q.budget, "BUDGET_EXCEEDED");
    let mut groups: BTreeMap<(i64, &str), Aggregate> = BTreeMap::new();
    let mut evidence = Sha256::new();
    let mut matches = 0usize;
    let zones = if q.zones.is_empty() {
        vec![("all", q.area)]
    } else {
        q.zones.iter().map(|(k, v)| (k.as_str(), *v)).collect()
    };
    ensure!(!stop.load(Ordering::Relaxed), "CANCELLED");
    for b in blocks {
        for row in rows(root, b)? {
            ensure!(!stop.load(Ordering::Relaxed), "CANCELLED");
            if row.dataset != q.dataset
                || row.metric != q.metric
                || row.seconds != q.seconds
                || !inside(q.area, row.point)
            {
                continue;
            }
            let stamp = row.check()?;
            if stamp < lo || stamp >= hi {
                continue;
            }
            let key = lo + (stamp - lo) / i64::from(q.bucket) * i64::from(q.bucket);
            let mut hit = false;
            for &(zone, area) in &zones {
                if inside(area, row.point) {
                    hit = true;
                    groups
                        .entry((key, zone))
                        .or_default()
                        .add(row.value.filter(|_| row.quality == 0))?;
                    ensure!(groups.len() <= 10000, "GROUP_LIMIT");
                }
            }
            if hit {
                matches += 1;
                let bytes = serde_json::to_vec(&row)?;
                evidence.update(&bytes);
                evidence.update(b"\n");
                if let Some(w) = out.as_mut() {
                    w.write_all(&bytes)?;
                    w.write_all(b"\n")?;
                }
            }
        }
    }
    let bins=groups.into_iter().map(|((t,z),v)|json!({"start":t,"zone":z,"count":v.n,"missing":v.missing,"min":v.min,"max":v.max,"sum":(v.n>0).then_some(v.sum),"mean":if v.n==0 {None} else {Some(v.sum/v.n as f64)}})).collect::<Vec<_>>();
    let mut value = json!({"version":h.version,"model":"metric-lexicon-v1","approximate":false,"query":q,"source_digest":format!("{:x}",evidence.finalize()),"unit":q.metric.unit(),"matched":matches,"groups":bins});
    value["digest"] = json!(hash(&serde_json::to_vec(&value)?));
    Ok(value)
}
pub(super) fn replay(root: &Path, h: &Head, r: &Value) -> Result<Value> {
    let version = r["version"].as_u64().context("BAD_RECEIPT")?;
    let mut old = h.clone();
    while old.version > version {
        let prior: Head = serde_json::from_slice(&object(
            root,
            old.previous.as_deref().context("NO_VERSION")?,
        )?)?;
        ensure!(prior.version < old.version, "BAD_HISTORY");
        old = prior;
    }
    ensure!(old.version == version, "NO_VERSION");
    let q = serde_json::from_value(r["query"].clone())?;
    let actual = execute(root, &old, &q, &AtomicBool::new(false), None)?;
    ensure!(&actual == r, "REPLAY_MISMATCH");
    Ok(actual)
}
pub(super) fn export(root: &Path, h: &Head, q: &Query, path: &Path) -> Result<Value> {
    let mut tmp = tempfile::NamedTempFile::new_in(
        path.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )?;
    let mut writer = std::io::BufWriter::new(tmp.as_file_mut());
    let r = execute(root, h, q, &AtomicBool::new(false), Some(&mut writer))?;
    writer.flush()?;
    drop(writer);
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(path)?;
    Ok(r)
}
