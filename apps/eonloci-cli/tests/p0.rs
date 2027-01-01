use eonloci_core::{Indexed, Plan, index::Indexes, run};
use eonloci_domain::model::*;
use eonloci_engine::{Role, Store};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;
#[path = "p0/local.rs"]
mod local;
#[path = "p0/series.rs"]
mod series;
const V: &str = "00000000-0000-4000-8000-000000000002";
const D: &str = "00000000-0000-4000-8000-000000000001";
const Q: &str = "fixtures/rain/query.json";
const FIX: &str = "fixtures/rain";
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}
fn cli(db: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_eonloci-cli"));
    c.current_dir(root()).arg("--db").arg(db);
    c
}
fn call(db: &Path, args: &[&str]) -> Value {
    let o = cli(db).args(args).output().unwrap();
    assert!(
        o.status.success(),
        "{args:?} {}",
        String::from_utf8_lossy(&o.stderr)
    );
    serde_json::from_slice(&o.stdout).unwrap()
}
fn err(db: &Path, args: &[&str], expected: &str) {
    let o = cli(db).args(args).output().unwrap();
    assert_eq!(o.status.code(), Some(2), "{args:?}");
    let s = String::from_utf8_lossy(&o.stderr);
    assert!(s.contains(expected), "{s}")
}
fn staged() -> TempDir {
    let t = tempfile::tempdir().unwrap();
    let db = t.path();
    call(db, &["init"]);
    call(db, &["import", FIX]);
    t
}
fn setup() -> TempDir {
    let t = staged();
    call(t.path(), &["publish", V]);
    t
}
fn write_json(path: &Path, v: &Value) {
    fs::write(path, serde_json::to_vec(v).unwrap()).unwrap()
}
fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}
fn copy_fixture(path: &Path) {
    for f in fs::read_dir(root().join(FIX)).unwrap() {
        let f = f.unwrap();
        fs::copy(f.path(), path.join(f.file_name())).unwrap();
    }
}
#[test]
fn integration() {
    let t = staged();
    let db = t.path();
    assert_eq!(call(db, &["catalog"]), json!([]));
    err(db, &["publish", V, "--role", "reader"], "ACCESS_DENIED");
    call(db, &["publish", V]);
    assert_eq!(call(db, &["import", FIX])["new"], false);
    let r = call(db, &["query", Q]);
    let g = read_json(&root().join(FIX).join("expected.json"));
    assert_eq!(r["rows"].as_array().unwrap().len(), 2);
    assert_eq!(r["missing_in_scope"], g["missing_in_scope"]);
    for i in 0..2 {
        for k in ["source_row", "station_id"] {
            assert_eq!(r["rows"][i][k], g["rows"][i][k])
        }
        assert_eq!(
            r["rows"][i]["rain_mm"].as_f64(),
            g["rows"][i]["rain_mm"].as_f64()
        )
    }
    for plan in ["scan", "time", "space", "both"] {
        let a = call(db, &["query", Q, "--plan", plan]);
        assert_eq!(a["digest"], r["digest"]);
        assert_eq!(a["stats"]["plan"], plan)
    }
    let params = json!([
        D,
        V,
        [110, 30, 110.1, 30.1],
        "2026-01-01T08:00:00Z",
        "2026-01-01T09:00:00Z",
        30,
        100
    ])
    .to_string();
    assert_eq!(
        call(db, &["sql", eonloci_core::SELECT, &params])["digest"],
        r["digest"]
    );
    for stmt in ["SELECT x", "SELECT 1; DELETE FROM observations"] {
        err(db, &["sql", stmt, &params], "UNSUPPORTED_SQL")
    }
    err(db, &["sql", eonloci_core::SELECT, "[]"], "BIND_TYPE");
    let csv = cli(db).args(["query", Q, "--csv"]).output().unwrap();
    assert!(csv.status.success());
    let text = String::from_utf8(csv.stdout).unwrap();
    assert_eq!(text.lines().count(), 3);
    assert!(text.contains(",B,obs-2,") && text.contains(",C,obs-3,"));
    let id = r["receipt_id"].as_str().unwrap();
    assert_eq!(call(db, &["verify", id])["verified"], true);
    call(db, &["revoke", D]);
    err(db, &["verify", id], "ACCESS_DENIED");
    err(db, &["query", Q], "ACCESS_DENIED");
    assert_eq!(call(db, &["catalog"]), json!([]));
}
#[test]
fn spatial_temporal_index_and_cancellation() {
    let mut s = eonloci_connect::batch(&root().join(FIX)).unwrap();
    let mut q: QueryV1 = serde_json::from_value(read_json(&root().join(Q))).unwrap();
    let flag = std::sync::atomic::AtomicBool::new(false);
    let a = run(&s, &q, 0, Plan::Scan, &flag).unwrap().0;
    s.observations.reverse();
    assert_eq!(a, run(&s, &q, 0, Plan::Scan, &flag).unwrap().0);
    q.area.region_id = Some("basin".into());
    q.area.bbox = None;
    let mut old = s.regions[0].clone();
    old.valid_until = Some(q.time.from);
    old.revision = "old".into();
    s.regions[0].valid_from = q.time.from;
    s.regions.push(old);
    s.regions[0].geometry[0].push(vec![
        [110.04, 30.04],
        [110.06, 30.04],
        [110.06, 30.06],
        [110.04, 30.06],
        [110.04, 30.04],
    ]);
    let page = run(&s, &q, 0, Plan::Scan, &flag).unwrap().0;
    assert_eq!(page.rows.len(), 1);
    assert_eq!(page.rows[0].station_id, "C");
    assert_eq!(page.rows[0].region_revision.as_deref(), Some("r1"));
    let base = s.observations.clone();
    for n in [0, 5000] {
        s.observations = (0..n)
            .map(|i| {
                let mut r = base[i % 7].clone();
                r.observation_id = format!("obs-{i}");
                r
            })
            .collect();
        let ix = Indexes::build(&s);
        let scan = run(&s, &q, 0, Plan::Scan, &flag).unwrap().0;
        for plan in [Plan::Both, Plan::Space, Plan::Time] {
            assert_eq!(scan, run(&Indexed(&s, &ix), &q, 0, plan, &flag).unwrap().0)
        }
    }
    flag.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(run(&s, &q, 0, Plan::Scan, &flag).is_err());
    q.time.from = "2026-01-01T23:00:00Z".parse().unwrap();
    q.time.until = "2026-01-02T00:00:00Z".parse().unwrap();
    flag.store(false, std::sync::atomic::Ordering::Relaxed);
    assert!(run(&s, &q, 0, Plan::Scan, &flag).unwrap().0.rows.is_empty());
}
#[test]
fn maps_and_backup() {
    let t = setup();
    let db = t.path();
    let files = tempfile::tempdir().unwrap();
    let png = files.path().join("a.png");
    let other = files.path().join("b.png");
    let geo = files.path().join("out.json");
    call(db, &["map", Q, png.to_str().unwrap()]);
    assert_eq!(&fs::read(&png).unwrap()[..8], b"\x89PNG\r\n\x1a\n");
    call(db, &["geojson", Q, geo.to_str().unwrap()]);
    assert_eq!(
        read_json(&geo)["features"][1]["properties"]["station_id"],
        "C"
    );
    assert_eq!(call(db, &["sample", V, "110.025", "30.075"])["value"], 0);
    assert_eq!(
        call(db, &["sample", V, "110.025", "30.025"])["value"],
        Value::Null
    );
    assert_eq!(call(db, &["sample", V, "110.075", "30.025"])["value"], 32);
    err(db, &["sample", V, "111", "30"], "OUTSIDE_RASTER");
    let mut q = read_json(&root().join(Q));
    q["time"] = json!({"from":"2026-01-01T12:00:00+08:00","until":"2026-01-01T13:00:00+08:00"});
    let noon = files.path().join("noon.json");
    write_json(&noon, &q);
    assert!(call(db, &["catalog", noon.to_str().unwrap()])[0]["asset"].is_null());
    assert_eq!(call(db, &["catalog", Q])[0]["asset"]["band"], 1);
    err(
        db,
        &["map", noon.to_str().unwrap(), other.to_str().unwrap()],
        "MISSING_FRAME",
    );
    let id = call(db, &["query", Q]);
    let copy = files.path().join("copy");
    let dest = files.path().join("restored");
    call(db, &["backup", copy.to_str().unwrap()]);
    call(&copy, &["restore", dest.to_str().unwrap()]);
    call(&dest, &["migrate"]);
    assert_eq!(
        call(&dest, &["verify", id["receipt_id"].as_str().unwrap()])["digest"],
        id["digest"]
    );
    call(&dest, &["map", Q, other.to_str().unwrap()]);
    assert_eq!(fs::read(png).unwrap(), fs::read(other).unwrap());
}
#[test]
fn versions_and_cursor() {
    let t = setup();
    let db = t.path();
    let files = tempfile::tempdir().unwrap();
    let f = files.path();
    copy_fixture(f);
    let p = f.join("query.json");
    let mut q = read_json(&p);
    q["version_id"] = Value::Null;
    q["limit"] = json!(1);
    write_json(&p, &q);
    let first = call(db, &["query", p.to_str().unwrap()]);
    let c = first["next_cursor"].as_str().unwrap();
    assert_eq!(first["rows"][0]["station_id"], "B");
    let m = f.join("manifest.json");
    let mut v = read_json(&m);
    v["version_id"] = json!("v2");
    v["batch_id"] = json!("b2");
    v["parent"] = json!(V);
    write_json(&m, &v);
    call(db, &["import", f.to_str().unwrap()]);
    call(db, &["publish", "v2"]);
    let next = call(db, &["next", c]);
    assert_eq!(next["rows"][0]["station_id"], "C");
    assert_eq!(next["version_id"], V);
    assert!(next["next_cursor"].is_null());
    call(db, &["switch", V]);
    assert_eq!(call(db, &["catalog"])[0]["version_id"], V);
    call(db, &["switch", "v2"]);
    call(db, &["drop-version", V]);
    err(db, &["verify", c], "VERSION_GONE");
}
#[test]
fn import_failures() {
    let t = setup();
    let db = t.path();
    let f = tempfile::tempdir().unwrap();
    copy_fixture(f.path());
    let dir = f.path().to_str().unwrap();
    let p = f.path().join("observations.csv");
    let data = fs::read_to_string(&p).unwrap();
    let generation = call(db, &["doctor"]);
    for (k, v, msg) in [
        (",mm,", ",cm,", "BAD_PERIOD"),
        ("obs-1,A", "obs-1,X", "UNKNOWN_STATION"),
        (",29,", ",-1,", "INVALID_RAIN"),
    ] {
        fs::write(&p, data.replace(k, v)).unwrap();
        err(db, &["import", dir, "--dry-run"], "row 1");
        err(db, &["import", dir], msg)
    }
    fs::write(&p, data.replace(",29,", ",28,")).unwrap();
    err(db, &["import", dir], "IDEMPOTENCY_CONFLICT");
    let m = f.path().join("manifest.json");
    let mut v = read_json(&m);
    v["srid"] = json!(3857);
    write_json(&m, &v);
    err(db, &["import", dir], "UNSUPPORTED_SRID");
    assert_eq!(generation, call(db, &["doctor"]));
}
#[test]
fn migration_lock_and_page_damage() {
    let t = tempfile::tempdir().unwrap();
    let db = t.path();
    Store::create(db).unwrap();
    let (lock, _) = Store::open(db, Role::Admin).unwrap();
    err(db, &["migrate"], "DATABASE_BUSY");
    drop(lock);
    let m = call(db, &["migrate"]);
    assert_eq!(m, call(db, &["migrate"]));
    assert_eq!(m["history"], json!([1]));
    let p = db.join("data1");
    let mut b = fs::read(&p).unwrap();
    b[99] ^= 1;
    fs::write(&p, &b).unwrap();
    err(db, &["doctor"], "CORRUPT_PAGE");
    fs::write(&p, &b[..100]).unwrap();
    err(db, &["doctor"], "TRUNCATED_PAGE");
}
#[test]
#[cfg(debug_assertions)]
fn crash_matrix() {
    for cut in [
        "before", "partial", "append", "synced", "page", "data", "meta", "reclaim",
    ] {
        let t = staged();
        let db = t.path();
        let s = cli(db)
            .env("EON_TEST_CRASH", cut)
            .args(["publish", V])
            .status()
            .unwrap();
        assert_eq!(s.code(), Some(86));
        for _ in 0..2 {
            let c = call(db, &["catalog"]);
            assert_eq!(
                c.as_array().unwrap().len(),
                usize::from(!matches!(cut, "before" | "partial" | "append")),
                "{cut}"
            );
        }
        call(db, &["publish", V]);
        assert_eq!(call(db, &["describe", V])["observations"], 7);
    }
}

#[test]
fn projection_and_replay() {
    let t = setup();
    let db = t.path();
    let params = json!([
        D,
        V,
        [110, 30, 110.1, 30.1],
        "2026-01-01T08:00:00Z",
        "2026-01-01T09:00:00Z",
        30,
        100
    ])
    .to_string();
    let sql = eonloci_core::SELECT
        .replace("SELECT *", "select station_id,rain_mm")
        .replace(
            "dataset_id = $1 AND version_id = $2",
            "version_id=$2 AND dataset_id=$1",
        );
    let a = call(db, &["sql", &sql, &params]);
    assert_eq!(a["rows"][0], json!({"station_id":"B","rain_mm":46.0}));
    assert_eq!(
        call(db, &["verify", a["receipt_id"].as_str().unwrap()])["result"]["rows"],
        a["rows"]
    );
    err(
        db,
        &["sql", &sql.replace("station_id", "private_field"), &params],
        "UNSUPPORTED_SQL",
    );
    err(
        db,
        &[
            "sql",
            &sql.replace("dataset_id=$1", "version_id=$2"),
            &params,
        ],
        "UNSUPPORTED_SQL",
    );
    call(db, &["revoke", D]);
    err(db, &["sql", &sql, &params], "ACCESS_DENIED");
}
#[test]
fn backup_and_index_corruption() {
    let t = setup();
    let db = t.path();
    {
        let (mut store, mut records) = Store::open(db, Role::Admin).unwrap();
        let (_, page) = records
            .iter_mut()
            .find(|(key, _)| key.starts_with("index/"))
            .unwrap();
        page[0] ^= 1;
        store.commit(&records).unwrap();
    }
    let r = call(db, &["query", Q]);
    assert_eq!(r["stats"]["plan"], "scan");
    call(db, &["reindex", V]);
    let again = call(db, &["query", Q]);
    assert_eq!(again["digest"], r["digest"]);
    assert_eq!(again["stats"]["plan"], "both");
    fs::write(db.join("wal"), b"bad-tail").unwrap();
    err(db, &["doctor"], "BAD_WAL_TAIL");
    fs::write(db.join("wal"), []).unwrap();
    let mut bytes = fs::read(db.join("identity")).unwrap();
    bytes[7] = b'9';
    fs::write(db.join("identity"), bytes).unwrap();
    err(db, &["doctor"], "UNSUPPORTED_FORMAT");
}
#[test]
#[cfg(debug_assertions)]
fn schema_upgrade_interruption() {
    for stage in ["partial", "synced", "meta"] {
        let f = tempfile::tempdir().unwrap();
        Store::create(f.path()).unwrap();
        let status = cli(f.path())
            .env("EON_TEST_CRASH", stage)
            .arg("migrate")
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(86));
        for _ in 0..2 {
            let d = call(f.path(), &["migrate"]);
            assert_eq!(d["history"], json!([1]));
            assert_eq!(d["generation"], 1)
        }
    }
}
#[test]
fn mappings_and_assets() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    copy_fixture(dir);
    let path = dir.join("stations.csv");
    let old = fs::read_to_string(&path).unwrap();
    fs::write(&path, old.replace("lon,lat", "longitude,latitude")).unwrap();
    write_json(
        &dir.join("mapping.json"),
        &json!({"longitude":"lon","latitude":"lat"}),
    );
    let first = eonloci_connect::batch(dir).unwrap();
    assert_eq!(first.stations.len(), 6);
    let asset = dir.join("grid.tif");
    let mut image = fs::read(&asset).unwrap();
    let i = image.len() - 2;
    image[i] = 27;
    fs::write(&asset, image).unwrap();
    let other = eonloci_connect::batch(dir).unwrap();
    assert_ne!(first.source_digest, other.source_digest);
    let db = setup();
    err(
        db.path(),
        &["import", dir.to_str().unwrap()],
        "IDEMPOTENCY_CONFLICT",
    );
    fs::rename(&asset, dir.join("offline.tif")).unwrap();
    assert!(eonloci_connect::batch(dir).is_err());
}
#[test]
fn invalid_geometry_and_overlap() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    copy_fixture(dir);
    let f = dir.join("regions.geojson");
    let mut doc = read_json(&f);
    let duplicate = doc["features"][0].clone();
    doc["features"].as_array_mut().unwrap().push(duplicate);
    write_json(&f, &doc);
    assert!(eonloci_connect::batch(dir).is_err());
    doc["features"].as_array_mut().unwrap().pop();
    doc["features"][0]["geometry"]["coordinates"] =
        json!([[[[1, 1], [2, 2], [2, 1], [1, 2], [1, 1]]]]);
    write_json(&f, &doc);
    assert!(eonloci_connect::batch(dir).is_err());
}
#[test]
fn oversized_request_then_short_request() {
    let t = setup();
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("invalid.json");
    let mut q = read_json(&root().join(Q));
    q["limit"] = json!(1001);
    write_json(&p, &q);
    err(t.path(), &["query", p.to_str().unwrap()], "LIMIT_EXCEEDED");
    assert_eq!(
        call(t.path(), &["query", Q])["rows"]
            .as_array()
            .unwrap()
            .len(),
        2
    )
}

#[test]
fn simultaneous_reader_writer() {
    let tmp = setup();
    let db = tmp.path();
    let (guard, _) = Store::open(db, Role::Admin).unwrap();
    std::thread::scope(|scope| {
        let mut tasks = vec![];
        for _ in 0..3 {
            tasks.push(scope.spawn(|| err(db, &["query", Q, "--role", "reader"], "DATABASE_BUSY")));
            tasks.push(scope.spawn(|| err(db, &["publish", V], "DATABASE_BUSY")));
        }
        for task in tasks {
            task.join().unwrap();
        }
    });
    drop(guard);
    let a = call(db, &["query", Q]);
    assert!(a["stats"]["operators"][0]["pages"].as_u64().unwrap() > 0);
    assert_eq!(a["stats"]["operators"][2]["rejected"], 4);
    assert_eq!(a["stats"]["matched"], 2);
}

#[test]
fn selective_pages_and_receipts() {
    let input = tempfile::tempdir().unwrap();
    copy_fixture(input.path());
    let mut csv = String::from(
        "observation_id,station_id,observed_at,period_seconds,rain_mm,unit,quality,source_id\n",
    );
    for i in 0..10000 {
        let hour = if i % 50 == 0 { 16 } else { 12 };
        csv.push_str(&format!(
            "{i},B,2026-01-01T{hour}:00:00+08:00,3600,41,mm,valid,{i}\n"
        ));
    }
    fs::write(input.path().join("observations.csv"), csv).unwrap();
    let t = tempfile::tempdir().unwrap();
    let db = t.path();
    call(db, &["init"]);
    call(db, &["import", input.path().to_str().unwrap()]);
    let before = call(db, &["publish", V]);
    assert_eq!(before["encoded_pages"], 1);
    assert_eq!(before["dirty_pages"], 1);
    assert_eq!(before["wal_bytes"], 16396);
    let tiny = cli(db)
        .env("EONLOCI_BUFFER_PAGES", "2")
        .args(["query", Q, "--role", "reader"])
        .output()
        .unwrap();
    assert!(tiny.status.success());
    let tiny: Value = serde_json::from_slice(&tiny.stdout).unwrap();
    assert_eq!(tiny["stats"]["buffer_pages"], 2);
    assert!(tiny["stats"]["sequential_reads"].as_u64().unwrap() > 0);
    assert_eq!(
        tiny["digest"],
        call(db, &["query", Q, "--role", "reader"])["digest"]
    );
    for n in ["0", "4097", "bad"] {
        let invalid = cli(db)
            .env("EONLOCI_BUFFER_PAGES", n)
            .arg("doctor")
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&invalid.stderr).contains("BAD_BUFFER_PAGES"));
    }
    assert_eq!(call(db, &["catalog"])[0]["observations"], 10000);
    assert_eq!(call(db, &["describe", V])["observations"], 10000);
    let ix = call(db, &["reindex", V]);
    assert_eq!(ix["changed"], false);
    assert_eq!(ix["wal_bytes"], 0);
    let scan = call(db, &["query", Q, "--plan", "scan"]);
    for plan in ["time", "both", "space"] {
        let r = call(db, &["query", Q, "--plan", plan]);
        assert_eq!(scan["digest"], r["digest"]);
        assert_eq!(r["stats"]["input"], 10000);
        if plan != "space" {
            assert!(r["stats"]["loaded_rows"].as_u64().unwrap() <= 512);
            assert!(
                r["stats"]["operators"][0]["pages"].as_u64().unwrap() * 2
                    < r["stats"]["database_pages"].as_u64().unwrap()
            );
        }
    }
    let mut q = read_json(&root().join(Q));
    q["time"] = json!({"from":"2027-01-01T00:00:00Z","until":"2027-01-01T01:00:00Z"});
    let file = input.path().join("empty.json");
    write_json(&file, &q);
    let empty = call(db, &["query", file.to_str().unwrap()]);
    assert_eq!(empty["stats"]["loaded_rows"], 0);
    assert_eq!(
        empty["digest"],
        call(db, &["query", file.to_str().unwrap(), "--plan", "scan"])["digest"]
    );
    assert_eq!(before["generation"], call(db, &["doctor"])["generation"]);
    let mut wide = read_json(&root().join(Q));
    wide["time"]["from"] = json!("2026-01-01T00:00:00Z");
    write_json(&file, &wide);
    let broad = call(db, &["query", file.to_str().unwrap()]);
    assert_eq!(broad["stats"]["matched"], 10000);
    assert_eq!(broad["stats"]["zone_pruning"], true);
    assert!(broad["stats"]["cache_evictions"].as_u64().unwrap() > 0);
    let next = call(db, &["next", broad["next_cursor"].as_str().unwrap()]);
    let mut ids: Vec<_> = (0..10000)
        .filter(|i| i % 50 != 0)
        .map(|i| i.to_string())
        .collect();
    ids.sort();
    for (r, id) in next["rows"].as_array().unwrap().iter().zip(&ids[100..200]) {
        assert_eq!(r["observation_id"], *id);
    }
    let id = scan["receipt_id"].as_str().unwrap();
    assert_eq!(call(db, &["verify", id])["digest"], scan["digest"]);
    fs::write(db.join(format!("{}.receipt", id.replace('-', ""))), b"bad").unwrap();
    err(db, &["verify", id], "BAD_RECEIPT");
    err(db, &["verify", "../identity"], "RECEIPT_NOT_FOUND");
}

#[test]
#[cfg(debug_assertions)]
fn delta_crash_matrix() {
    let base = setup();
    {
        let (mut store, mut rows) = Store::open(base.path(), Role::Admin).unwrap();
        for n in 0..48 {
            rows.insert(format!("z/{n:03}"), vec![3; 6900]);
        }
        store.commit(&rows).unwrap();
    }
    for cut in [
        "before", "partial", "append", "synced", "page", "data", "meta", "reclaim",
    ] {
        let t = tempfile::tempdir().unwrap();
        let db = t.path().join("copy");
        let image = t.path().join("backup");
        call(base.path(), &["backup", image.to_str().unwrap()]);
        call(&image, &["restore", db.to_str().unwrap()]);
        let status = cli(&db)
            .env("EON_TEST_CRASH", cut)
            .args(["revoke", D])
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(86));
        if cut == "synced" {
            let wal = fs::read(db.join("wal")).unwrap();
            assert!(wal.starts_with(b"EONDL001") && wal.len() < 8192 * 5);
        }
        for _ in 0..2 {
            call(&db, &["doctor"]);
            let visible = call(&db, &["catalog"]);
            assert_eq!(
                visible.as_array().unwrap().len(),
                usize::from(matches!(cut, "before" | "partial" | "append")),
                "{cut}"
            );
        }
    }
}

#[path = "p0/reliability.rs"]
mod reliability;

#[path = "p0/session.rs"]
mod session;
