//! Exercise the ordinary CSV -> CLI -> page engine -> fresh CLI process path.
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{BufWriter, Write},
    path::Path,
    process::Command,
    time::Instant,
};
fn main() -> Result<()> {
    let exe = std::env::args_os()
        .nth(1)
        .expect("pass the CLI executable path");
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/rain");
    // Capacity run uses independent temporary stores. It does not lift the per-file cap.
    let capacity = std::env::args_os()
        .nth(2)
        .is_some_and(|s| s == "--ten-million");
    let cases = if capacity { 10 } else { 4 };
    for part in 0..cases {
        let n = if capacity || part >= 2 {
            1_000_000
        } else {
            100_000
        };
        let clustered = part % 2 == 1;
        let t = tempfile::tempdir()?;
        let input = t.path().join("input");
        fs::create_dir(&input)?;
        for name in [
            "stations.csv",
            "manifest.json",
            "regions.geojson",
            "grid.tif",
        ] {
            fs::copy(base.join(name), input.join(name))?;
        }
        let mut f = BufWriter::new(File::create(input.join("observations.csv"))?);
        writeln!(
            f,
            "observation_id,station_id,observed_at,period_seconds,rain_mm,unit,quality,source_id"
        )?;
        let mut seed = 42_u64 + if capacity { part as u64 } else { 0 };
        for i in 0..n {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let station = if clustered && i % 10 != 0 {
                'B'
            } else {
                (b'A' + ((seed >> 32) % 6) as u8) as char
            };
            let value = if i % 97 == 0 { ",missing" } else { "41,valid" };
            let (amount, quality) = value.split_once(',').unwrap();
            let hour = if i % 100 == 0 { 16 } else { 12 };
            writeln!(
                f,
                "{id},{station},2026-01-01T{hour}:00:00Z,3600,{amount},mm,{quality},{id}",
                id = if capacity { part * n + i } else { i }
            )?;
        }
        f.flush()?;
        drop(f);
        let mut q: Value = serde_json::from_slice(&fs::read(base.join("query.json"))?)?;
        q["time"] = json!({"from":"2026-01-01T16:00:00Z","until":"2026-01-01T17:00:00Z"});
        let query = t.path().join("q.json");
        fs::write(&query, serde_json::to_vec(&q)?)?;
        let cli = |args: &[&str]| -> Result<Value> {
            let o = Command::new(&exe)
                .arg("--db")
                .arg(t.path().join("db"))
                .args(args)
                .output()?;
            ensure!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            Ok(serde_json::from_slice(&o.stdout)?)
        };
        cli(&["init"])?;
        let start = Instant::now();
        let batch = cli(&["import", input.to_str().unwrap()])?;
        let staged = start.elapsed().as_secs_f64();
        let published = cli(&["publish", batch["version_id"].as_str().unwrap()])?;
        let publish = start.elapsed().as_secs_f64();
        let timer = Instant::now();
        let result = cli(&[
            "query",
            query.to_str().unwrap(),
            "--plan",
            "time",
            "--role",
            "reader",
        ])?;
        let elapsed = timer.elapsed().as_millis();
        let scan = cli(&[
            "query",
            query.to_str().unwrap(),
            "--plan",
            "scan",
            "--role",
            "reader",
        ])?;
        ensure!(
            result["digest"] == scan["digest"] && result["stats"]["input"] == n,
            "scan mismatch"
        );
        println!(
            "{}",
            json!({"part":part,"digest":result["digest"],"encoded_pages":published["encoded_pages"],"dirty_pages":published["dirty_pages"],"publish_wal_bytes":published["wal_bytes"],"publish_data_bytes":published["data_bytes_written"],"rows":n,"clustered":clustered,"stage_seconds":staged,"import_publish_rows_sec":n as f64/publish,"open_query_ms":elapsed,"stats":result["stats"]})
        );
    }
    Ok(())
}
