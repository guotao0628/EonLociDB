//! Run the actual CLI repeatedly against disposable stores, keeping the same
//! writer directory across cycles. Emit one JSON sample per completed cycle.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let cli = fs::canonicalize(args.next().context("CLI path required")?)?;
    let seconds = args
        .next()
        .context("duration in seconds required")?
        .to_string_lossy()
        .parse::<u64>()?;
    let interval = args
        .next()
        .map_or(Ok(30), |v| v.to_string_lossy().parse::<u64>())?;
    let root = tempfile::tempdir()?;
    let db = root.path().join("db");
    let input = root.path().join("input");
    fs::create_dir(&input)?;
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/rain");
    for item in fs::read_dir(&fixture)? {
        let item = item?;
        fs::copy(item.path(), input.join(item.file_name()))?;
    }
    let mut query: Value = serde_json::from_slice(&fs::read(input.join("query.json"))?)?;
    query["version_id"] = Value::Null;
    let q = input.join("query.json");
    fs::write(&q, serde_json::to_vec(&query)?)?;
    let run = |base: &Path, args: &[&str]| -> Result<Value> {
        let r = Command::new(&cli)
            .arg("--db")
            .arg(base)
            .args(args)
            .output()?;
        ensure!(
            r.status.success(),
            "{} {}",
            args[0],
            String::from_utf8_lossy(&r.stderr)
        );
        Ok(serde_json::from_slice(&r.stdout)?)
    };
    let path = |p: &Path| p.to_string_lossy().into_owned();
    run(&db, &["init"])?;
    let first = run(&db, &["import", &path(&fixture)])?;
    let v = first["version_id"].as_str().context("version")?;
    run(&db, &["publish", v])?;
    let file = input.join("manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&file)?)?;
    manifest["version_id"] = json!("alternate");
    manifest["parent"] = json!(v);
    manifest["batch_id"] = json!("alternate");
    fs::write(&file, serde_json::to_vec(&manifest)?)?;
    run(&db, &["import", &path(&input)])?;
    run(&db, &["publish", "alternate"])?;
    let mut baseline = [Value::Null, Value::Null];
    let start = Instant::now();
    let mut cycles = 0usize;
    loop {
        let tick = Instant::now();
        let i = cycles % 2;
        let revision = [v, "alternate"][i];
        let replay = run(&db, &["import", &path(&input)])?;
        ensure!(replay["new"] == false, "idempotency");
        let commit = run(&db, &["switch", revision])?;
        let r = run(&db, &["query", &path(&q), "--plan", "auto"])?;
        ensure!(
            r["version_id"] == revision
                && r["rows"][0]["station_id"] == "B"
                && r["rows"][1]["station_id"] == "C"
                && r["missing_in_scope"] == 1,
            "wrong selection"
        );
        if baseline[i].is_null() {
            baseline[i] = r["digest"].clone();
        }
        ensure!(baseline[i] == r["digest"], "result drift");
        let copy = tempfile::tempdir_in(root.path())?;
        let image = copy.path().join("image");
        let restored = copy.path().join("restored");
        run(&db, &["backup", &path(&image)])?;
        ensure!(
            run(&image, &["restore", &path(&restored)])?["verified"] == true,
            "inventory"
        );
        let verify = run(
            &restored,
            &["verify", r["receipt_id"].as_str().context("receipt")?],
        )?;
        ensure!(
            verify["verified"] == true && verify["digest"] == baseline[i],
            "replay drift"
        );
        let audit = run(&restored, &["doctor", "--deep"])?;
        cycles += 1;
        ensure!(
            audit["receipts"] == cycles && audit["generation"] == commit["generation"],
            "snapshot mismatch"
        );
        let bytes = fs::read_dir(&db)?.try_fold(0u64, |sum, f| {
            Ok::<_, std::io::Error>(sum + f?.metadata()?.len())
        })?;
        let elapsed = start.elapsed().as_secs();
        println!(
            "{}",
            json!({"cycle":cycles,"elapsed_s":elapsed,"duration_ms":tick.elapsed().as_millis(),"db_bytes":bytes,"receipts":audit["receipts"],"generation":commit["generation"],"digest":r["digest"]})
        );
        if elapsed >= seconds && cycles >= 2 {
            break;
        }
        std::thread::sleep(
            Duration::from_secs(interval.min(seconds.saturating_sub(elapsed)))
                .saturating_sub(tick.elapsed()),
        );
    }
    println!(
        "{}",
        json!({"passed":true,"cycles":cycles,"elapsed_s":start.elapsed().as_secs()})
    );
    Ok(())
}
