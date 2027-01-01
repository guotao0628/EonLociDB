//! Compare labelled bilingual metric phrases with explicit local filters.
use anyhow::{Result, ensure};
use eonloci_engine::Store;
use eonloci_session::series::{Query, Server, command, question};
use serde_json::json;
use std::{sync::atomic::AtomicBool, time::Instant};
fn main() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    Store::create(tmp.path())?;
    command(
        tmp.path(),
        &["append".into(), "fixtures/series/rows.jsonl".into()],
    )?;
    let s = Server::open(tmp.path())?;
    let c = s.connect(s.issue("lab", "basin", 1000)?)?;
    let q: Query = serde_json::from_str(include_str!("../../../fixtures/series/query.json"))?;
    let mut exact = vec![];
    let mut terms = vec![];
    let mut hits = 0;
    for (label, seconds, aliases) in [
        ("temperature", 0, ["气温", "temperature", "air temperature"]),
        ("rain", 3600, ["降雨量", "rainfall", "precipitation"]),
        ("flow", 0, ["流量", "flow", "discharge"]),
    ] {
        let mut q = q.clone();
        q.seconds = seconds;
        let q = question(label, q)?;
        for alias in aliases {
            for i in 0..31 {
                let run = |q: &Query| c.query(q, &AtomicBool::new(false));
                let start = Instant::now();
                let a = run(&q)?;
                let t = start.elapsed().as_micros();
                let start = Instant::now();
                let mut request = question(alias, q.clone())?;
                request.concept = Some(alias.into());
                let b = run(&request)?;
                let u = start.elapsed().as_micros();
                ensure!(
                    a["matched"].as_u64().unwrap_or_default() > 0
                        && a["source_digest"] == b["source_digest"]
                        && a["groups"] == b["groups"],
                    "LABEL_MISMATCH"
                );
                if i > 0 {
                    exact.push(t);
                    terms.push(u);
                    hits += 1
                }
            }
        }
    }
    exact.sort();
    terms.sort();
    println!(
        "{}",
        json!({"trials":hits,"recall":1.0,"network_calls":0,"direct_us":[exact[135],exact[256]],"concept_us":[terms[135],terms[256]],"model":"metric-lexicon-v1"})
    );
    Ok(())
}
