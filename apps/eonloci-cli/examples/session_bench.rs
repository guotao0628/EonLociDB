//! Compare repeated queries within one process. OS cache state is uncontrolled.
use anyhow::{Context, Result, ensure};
use eonloci_core::Plan;
use eonloci_domain::model::{QueryV1, hash};
use eonloci_session::{Db, Role};
use serde_json::json;
use std::{path::Path, time::Instant};

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let path = args.next().context("database directory required")?;
    let query = args.next().context("query file required")?;
    let mut q: QueryV1 = serde_json::from_slice(&std::fs::read(query)?)?;
    let mut db = Db::open(Path::new(&path), Role::Reader, true)?;
    let reference = db.query(&mut q, Plan::Scan, false, 0, None)?;
    let digest = hash(&reference.page)?;
    drop(reference);
    for (plan, auto) in [(Plan::Scan, false), (Plan::Both, true)] {
        let mut samples = vec![];
        let mut pages = 0;
        let mut logical = 0;
        let mut loaded = 0;
        for i in 0..31 {
            let t = Instant::now();
            let result = db.query(&mut q, plan, auto, 0, None)?;
            let elapsed = t.elapsed().as_micros();
            ensure!(hash(&result.page)? == digest, "RESULT_DRIFT");
            if i != 0 {
                samples.push(elapsed);
                pages += result.metrics["page_loads"]
                    .as_u64()
                    .context("page loads")?;
                logical += result.metrics["logical_pages"].as_u64().context("logic")?;
                loaded += result.loaded;
            }
        }
        samples.sort_unstable();
        println!(
            "{}",
            json!({"auto":auto,"frames":db.store.buffer_stats().0,"runs":samples.len(),"failures":0,
            "p50_us":(samples[14]+samples[15])/2,"p95_us":samples[28],"sorted_us":samples,"digest":digest,
            "page_bytes_loaded":pages*8192,"logical_pages":logical,"loaded_rows":loaded})
        );
    }
    Ok(())
}
