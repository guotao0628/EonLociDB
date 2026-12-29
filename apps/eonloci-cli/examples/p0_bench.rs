//! Measures a shared, immutable query snapshot. No CLI startup in hot samples.
use anyhow::Result;
use eonloci_core::{Indexed, Plan, index::Indexes, run};
use eonloci_domain::model::*;
use eonloci_engine::{Records, Role, Store};
use serde_json::json;
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};
fn main() -> Result<()> {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/rain");
    let query: QueryV1 = serde_json::from_slice(&std::fs::read(fixture.join("query.json"))?)?;
    let flag = AtomicBool::new(false);
    for n in [100000_usize, 1000000] {
        for clustered in [false, true] {
            let t = tempfile::tempdir()?;
            let db = t.path();
            Store::create(db)?;
            let mut s = eonloci_connect::batch(&fixture)?;
            let template = s.observations[1].clone();
            s.observations.clear();
            let mut seed = 42_u64;
            let mut random = || {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                ((seed >> 32) as u32) as f64 / u32::MAX as f64
            };
            let mut records = Records::new();
            for i in 0..n {
                let p = if i % 997 == 0 {
                    [110.1, 30.04]
                } else if clustered {
                    [110.04 + random() * 0.02, 30.04 + random() * 0.02]
                } else {
                    [110. + 0.1 * random(), 30. + 0.1 * random()]
                };
                let bucket = (i % 1000) as u32;
                let rain = if i % 97 == 0 {
                    u32::MAX
                } else {
                    31000 + (random() * 40000.) as u32
                };
                let b = records.entry(format!("chunk{:08}", i / 300)).or_default();
                b.extend(p[0].to_le_bytes());
                b.extend(p[1].to_le_bytes());
                b.extend(bucket.to_le_bytes());
                b.extend(rain.to_le_bytes());
            }
            let (mut engine, _) = Store::open(db, Role::Admin)?;
            let begin = Instant::now();
            engine.commit(&records)?;
            let rate = n as f64 / begin.elapsed().as_secs_f64();
            drop(records);
            drop(engine);
            let cold = Instant::now();
            let (_engine, records) = Store::open(db, Role::Reader)?;
            for block in records.values() {
                for row in block.as_chunks::<24>().0.iter() {
                    let mut r = template.clone();
                    let i = s.observations.len();
                    r.observation_id = format!("{i:07}");
                    r.source_id = format!("s{i}");
                    r.source_row = i + 1;
                    r.point = [
                        f64::from_le_bytes(row[0..8].try_into()?),
                        f64::from_le_bytes(row[8..16].try_into()?),
                    ];
                    r.observed_at += Duration::from_secs(
                        u32::from_le_bytes(row[16..20].try_into()?) as u64 * 3600,
                    );
                    let amount = u32::from_le_bytes(row[20..24].try_into()?);
                    r.rain_milli = (amount != u32::MAX).then_some(amount as i64);
                    s.observations.push(r)
                }
            }
            assert_eq!(s.observations.len(), n);
            let ix = Indexes::build(&s);
            let src = Indexed(&s, &ix);
            let cold_ms = cold.elapsed().as_millis();
            for hours in [1, 10, 100] {
                let mut q = query.clone();
                q.time.until = q.time.from + Duration::from_secs(hours * 3600);
                let reference = run(&s, &q, 0, Plan::Scan, &flag)?.0;
                let (actual, stats) = run(&src, &q, 0, Plan::Time, &flag)?;
                assert_eq!(actual, reference);
                for workers in [1, 8] {
                    let once = || {
                        let start = Instant::now();
                        let out = run(&src, &q, 0, Plan::Time, &flag).unwrap();
                        std::hint::black_box(out);
                        start.elapsed().as_micros()
                    };
                    let sample = |count: usize| {
                        std::thread::scope(|scope| {
                            let handles = (0..workers)
                                .map(|id| {
                                    scope.spawn(move || {
                                        (id..count)
                                            .step_by(workers)
                                            .map(|_| once())
                                            .collect::<Vec<_>>()
                                    })
                                })
                                .collect::<Vec<_>>();
                            handles
                                .into_iter()
                                .flat_map(|h| h.join().unwrap())
                                .collect::<Vec<_>>()
                        })
                    };
                    for round in 1..=3 {
                        sample(20);
                        let mut us = sample(200);
                        us.sort_unstable();
                        println!(
                            "{}",
                            json!({"rows":n,"clustered":clustered,"concurrency":workers,"selectivity":hours as f64/1000.,"round":round,"samples":us.len(),"p50_us":us[99],"p95_us":us[189],"p99_us":us[197],"snapshot_load_build_ms":cold_ms,"packed_write_rows_sec":rate,"stats":stats})
                        );
                    }
                }
            }
        }
    }
    Ok(())
}
