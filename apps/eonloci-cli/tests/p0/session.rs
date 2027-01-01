use super::*;
use eonloci_session::{Db, Receipt, now};
use std::sync::{Arc, Barrier};

fn data(n: usize) -> TempDir {
    let tmp = tempfile::tempdir().unwrap();
    copy_fixture(tmp.path());
    let mut csv = String::from(
        "observation_id,station_id,observed_at,period_seconds,rain_mm,unit,quality,source_id\n",
    );
    for i in 0..n {
        let station = if i % 2 == 0 { "C" } else { "B" };
        csv.push_str(&format!(
            "{i:06},{station},2026-01-01T16:00:00+08:00,3600,41,mm,valid,{i}\n"
        ));
    }
    fs::write(tmp.path().join("observations.csv"), csv).unwrap();
    tmp
}
fn prepared(n: usize, width: &str, layout: &str, chunk: &str) -> (TempDir, Value) {
    let src = data(n);
    let tmp = tempfile::tempdir().unwrap();
    call(tmp.path(), &["init"]);
    let o = cli(tmp.path())
        .env("EONLOCI_SORT_ROWS", chunk)
        .env("EONLOCI_BLOCK_ROWS", width)
        .env("EONLOCI_LAYOUT", layout)
        .arg("import")
        .arg(src.path())
        .output()
        .unwrap();
    assert!(o.status.success(), "{o:?}");
    let info = serde_json::from_slice(&o.stdout).unwrap();
    call(tmp.path(), &["publish", V]);
    (tmp, info)
}

#[test]
fn sorted_runs_and_layouts() {
    let (a, first) = prepared(1025, "64", "spatial", "30");
    let (b, second) = prepared(1025, "512", "time", "2048");
    assert_eq!(first["digest"], second["digest"]);
    assert!(first["spill_bytes"].as_u64().unwrap() > 0);
    assert_eq!(second["spill_bytes"], 0);
    let src = data(1);
    let mut q = read_json(&root().join(Q));
    let file = src.path().join("query.json");
    let path = file.to_str().unwrap();
    for bbox in [
        json!([110.04, 30.04, 110.06, 30.06]),
        json!([-180, -90, 180, 90]),
        json!([1, 1, 2, 2]),
    ] {
        q["area"]["bbox"] = bbox;
        write_json(&file, &q);
        let scan = call(b.path(), &["query", path, "--plan", "scan"]);
        let auto = call(a.path(), &["query", path, "--plan", "auto"]);
        assert_eq!(auto["digest"], scan["digest"]);
        if q["area"]["bbox"][0] == 110.04 {
            assert_eq!(auto["stats"]["plan"], "space");
        }
    }
    q["area"] = json!({"region_id":"basin","srid":4326});
    write_json(&file, &q);
    for t in [a, b] {
        assert_eq!(
            call(t.path(), &["query", path, "--plan", "auto"])["digest"],
            call(t.path(), &["query", path, "--plan", "scan"])["digest"]
        );
        assert_eq!(call(t.path(), &["reindex", V])["changed"], false);
        call(t.path(), &["doctor", "--deep"]);
    }
}

#[test]
fn keyset_depth_and_full_export() {
    let (tmp, _) = prepared(1005, "128", "spatial", "97");
    let db = tmp.path();
    let out = tempfile::tempdir().unwrap();
    let mut query = read_json(&root().join(Q));
    query["limit"] = json!(10);
    let path = out.path().join("q.json");
    write_json(&path, &query);
    let q = path.to_str().unwrap();
    let mut r = call(db, &["query", q]);
    let mut rows = vec![];
    loop {
        assert_eq!(r["stats"]["execution"]["row_buffer_bound"], 10);
        if !rows.is_empty() {
            assert_eq!(r["stats"]["execution"]["pagination"], "keyset");
        }
        rows.extend_from_slice(r["rows"].as_array().unwrap());
        if r["truncated"] == false {
            break;
        }
        r = call(db, &["next", r["next_cursor"].as_str().unwrap()]);
    }
    assert_eq!(rows.len(), 1005);
    assert_eq!(
        r["digest"],
        call(db, &["verify", r["receipt_id"].as_str().unwrap()])["digest"]
    );
    {
        let mut handle = eonloci_session::Db::local(db, false).unwrap();
        let meta = handle.directory().unwrap();
        assert!(meta["observed_range"][V].is_array());
        let first = handle
            .sorted(
                r["receipt_id"].as_str().unwrap(),
                eonloci_session::local::Order {
                    field: "observed_at".into(),
                    descending: true,
                },
            )
            .unwrap();
        let next = handle.mapped_next(&first.receipt).unwrap();
        let mut expected = rows.clone();
        expected.sort_by(|a, b| {
            b["observed_at"]
                .as_str()
                .cmp(&a["observed_at"].as_str())
                .then_with(|| {
                    a["observation_id"]
                        .as_str()
                        .cmp(&b["observation_id"].as_str())
                })
        });
        assert_eq!(first.result["rows"], json!(expected[..10]));
        assert_eq!(next.result["rows"], json!(expected[10..20]));
    }
    let jsonl = out.path().join("full.jsonl");
    let report = call(
        db,
        &[
            "export-receipt",
            r["receipt_id"].as_str().unwrap(),
            jsonl.to_str().unwrap(),
            "1005",
        ],
    );
    assert_eq!(report["emitted"], 1005);
    let actual: Vec<Value> = fs::read_to_string(jsonl)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(actual, rows);
    let geo = out.path().join("all.geojson");
    let dst = geo.to_str().unwrap();
    err(db, &["export", q, dst, "1004"], "EXPORT_LIMIT");
    assert!(!geo.exists());
    if cfg!(debug_assertions) {
        assert!(
            !cli(db)
                .env("EON_TEST_IO", "export")
                .args(["export", q, dst, "1005"])
                .status()
                .unwrap()
                .success()
        );
        assert!(!geo.exists());
    }
    assert_eq!(call(db, &["export", q, dst, "1005"])["emitted"], 1005);
    let obj = read_json(&geo);
    let features = obj["features"].as_array().unwrap();
    assert_eq!(features.len(), rows.len());
    for (r, f) in rows.iter().zip(features) {
        assert_eq!(r, &f["properties"]);
    }
    let csv = out.path().join("all.csv");
    call(db, &["export", q, csv.to_str().unwrap(), "1005"]);
    assert_eq!(fs::read_to_string(csv).unwrap().lines().count(), 1006);
}

#[test]
fn receipt_retention() {
    let t = setup();
    let db = t.path();
    let live = call(db, &["query", Q]);
    let mut ids = vec![];
    {
        let d = Db::open(db, Role::Admin, true).unwrap();
        let mut r = d
            .receipt(live["receipt_id"].as_str().unwrap(), false)
            .unwrap();
        r.expiry = now().unwrap() - 1;
        for _ in 0..2 {
            let id = uuid::Uuid::new_v4();
            let rec: Receipt = r.clone();
            d.store
                .save_receipt(
                    &id.simple().to_string(),
                    &serde_json::to_vec(&(id.to_string(), rec)).unwrap(),
                )
                .unwrap();
            ids.push(id.to_string());
        }
    }
    err(
        db,
        &["prune", "0", "--apply", "--role", "reader"],
        "ACCESS_DENIED",
    );
    call(db, &["retain", &ids[0]]);
    let preview = call(db, &["prune", "0"]);
    assert_eq!(preview["eligible"], 1);
    assert_eq!(preview["removed"], 0);
    assert_eq!(call(db, &["prune", "0", "--apply"])["removed"], 1);
    call(db, &["verify", &ids[0]]);
    call(db, &["verify", live["receipt_id"].as_str().unwrap()]);
    assert_eq!(call(db, &["receipts"])["files"], 2);
    call(db, &["unretain", &ids[0]]);
    assert_eq!(call(db, &["prune", "0", "--apply"])["removed"], 1);
}

#[test]
fn shared_generation_and_cli_equivalence() {
    let t = tempfile::tempdir().unwrap();
    let db = t.path();
    call(db, &["init"]);
    let q: QueryV1 = serde_json::from_value(read_json(&root().join(Q))).unwrap();
    let mut writer = Db::open(db, Role::Admin, false).unwrap();
    let (_, fresh, _) = writer.import(&root().join(FIX)).unwrap();
    assert!(fresh);
    writer.publish(V, false).unwrap();
    let input = data(8);
    let path = input.path().join("manifest.json");
    let mut m = read_json(&path);
    m["version_id"] = json!("v2");
    m["parent"] = json!(V);
    m["batch_id"] = json!("b2");
    write_json(&path, &m);
    writer.import(input.path()).unwrap();
    writer.publish("v2", false).unwrap();
    writer.publish(V, true).unwrap();
    let readers = writer.readers(D).unwrap();
    let digest = hash(&readers.query(&q).unwrap().0).unwrap();
    for n in [1, 4, 8] {
        let old = Arc::downgrade(&readers.pin().unwrap());
        let sync = Arc::new(Barrier::new(n + 1));
        std::thread::scope(|scope| {
            for _ in 0..n {
                let sync = sync.clone();
                let readers = readers.clone();
                scope.spawn(move || {
                    let pinned = readers.pin().unwrap();
                    sync.wait();
                    sync.wait();
                    assert_eq!(pinned.manifest.version_id, V);
                    assert_eq!(readers.pin().unwrap().manifest.version_id, "v2");
                });
            }
            sync.wait();
            writer.publish("v2", true).unwrap();
            readers.refresh(&writer, D).unwrap();
            assert!(old.upgrade().is_some());
            sync.wait();
        });
        assert!(old.upgrade().is_none());
        writer.publish(V, true).unwrap();
        readers.refresh(&writer, D).unwrap();
    }
    drop(writer);
    assert_eq!(call(db, &["query", Q])["digest"], digest);
}

#[test]
fn raster_and_date_line() {
    let mut snapshot = eonloci_connect::batch(&root().join(FIX)).unwrap();
    let raster = snapshot.raster.as_mut().unwrap();
    let [w, s, e, n] = raster.bbox;
    assert_eq!(raster.sample([w, n]).unwrap(), Some(0));
    assert!(raster.sample([e, n]).is_err());
    assert!(raster.sample([w, s]).is_err());
    assert!(raster.sample([f64::NAN, n]).is_err());
    raster.pixels.clear();
    assert!(raster.sample([w, n]).is_err());
    assert!(bounds([179., 0., -179., 1.]).is_err());
    assert!(
        eonloci_core::polygon(&vec![vec![vec![
            [179., 0.],
            [-179., 0.],
            [-179., 1.],
            [179., 0.]
        ]]])
        .is_err()
    );
}

#[test]
fn exported_counts_and_csv_metadata() {
    for n in [0, 1, 1000, 1001] {
        let (tmp, _) = prepared(n.max(1), "256", "time", "128");
        let out = tempfile::tempdir().unwrap();
        let file = out.path().join("result.csv");
        let mut query = read_json(&root().join(Q));
        if n == 0 {
            query["filter"]["value"] = json!(100);
        }
        let q = out.path().join("q.json");
        write_json(&q, &query);
        let q = q.to_str().unwrap();
        let r = call(tmp.path(), &["export", q, file.to_str().unwrap(), "1001"]);
        assert_eq!(r["matched"], n);
        assert_eq!(r["emitted"], n);
        assert_eq!(fs::read_to_string(&file).unwrap().lines().count(), n + 1);
        err(
            tmp.path(),
            &["export", q, file.to_str().unwrap(), "1001"],
            "DESTINATION_EXISTS",
        );
        let page = cli(tmp.path())
            .args(["query", q, "--csv"])
            .output()
            .unwrap();
        let info: Value = serde_json::from_slice(&page.stderr).unwrap();
        assert_eq!(info["emitted"], n.min(100));
        assert_eq!(info["truncated"], n > 100);
    }
}

#[test]
fn region_gap_is_preserved_and_holes_excluded() {
    let src = data(600);
    let regions = src.path().join("regions.geojson");
    let mut collection = read_json(&regions);
    let f = &mut collection["features"][0];
    f["geometry"]["coordinates"][0]
        .as_array_mut()
        .unwrap()
        .push(json!([
            [110.04, 30.04],
            [110.06, 30.04],
            [110.06, 30.06],
            [110.04, 30.06],
            [110.04, 30.04]
        ]));
    f["properties"]["valid_from"] = json!("2026-01-01T08:00:00Z");
    write_json(&regions, &collection);
    let csv = src.path().join("observations.csv");
    let rows = fs::read_to_string(&csv)
        .unwrap()
        .replace("000001,B,2026-01-01T16", "000001,B,2026-01-01T15");
    fs::write(&csv, rows).unwrap();
    let mut q = read_json(&root().join(Q));
    q["area"] = json!({"srid":4326,"region_id":"basin"});
    q["time"]["from"] = json!("2026-01-01T15:00:00+08:00");
    let file = src.path().join("query.json");
    write_json(&file, &q);
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path();
    call(db, &["init"]);
    call(db, &["import", src.path().to_str().unwrap()]);
    call(db, &["publish", V]);
    let r = call(db, &["query", file.to_str().unwrap(), "--plan", "auto"]);
    assert_eq!(r["stats"]["matched"], 300);
    assert_eq!(r["rows"][0]["station_id"], "C");
    assert_eq!(r["warnings"], json!(["REGION_GAP"]));
    assert_eq!(
        r["digest"],
        call(db, &["query", file.to_str().unwrap(), "--plan", "scan"])["digest"]
    );
}

#[cfg(debug_assertions)]
#[test]
fn recovery_can_restart_mid_replay() {
    let src = data(1500);
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path();
    call(db, &["init"]);
    for (stage, args) in [
        ("synced", vec!["import", src.path().to_str().unwrap()]),
        ("page", vec!["doctor"]),
        ("meta", vec!["doctor"]),
    ] {
        assert_eq!(
            cli(db)
                .env("EON_TEST_CRASH", stage)
                .args(args)
                .status()
                .unwrap()
                .code(),
            Some(86)
        );
    }
    assert_eq!(call(db, &["staged"]).as_array().unwrap().len(), 1);
    call(db, &["publish", V]);
    for (stage, args) in [
        ("synced", vec!["grant", D]),
        ("page", vec!["doctor"]),
        ("meta", vec!["doctor"]),
    ] {
        assert_eq!(
            cli(db)
                .env("EON_TEST_CRASH", stage)
                .args(args)
                .status()
                .unwrap()
                .code(),
            Some(86)
        );
    }
    assert_eq!(call(db, &["query", Q])["stats"]["matched"], 1500);
    call(db, &["doctor", "--deep"]);
}

#[test]
fn interactive_sort_limit_preserves_original_query() {
    let (tmp, _) = prepared(10001, "128", "spatial", "97");
    let mut db = Db::local(tmp.path(), false).unwrap();
    let first = db.mapped(&fs::read(root().join(Q)).unwrap()).unwrap();
    let Err(err) = db.sorted(
        &first.receipt,
        eonloci_session::local::Order {
            field: "rain_mm".into(),
            descending: true,
        },
    ) else {
        panic!("unbounded sort")
    };
    assert!(err.to_string().contains("SORT_LIMIT"));
    assert_eq!(db.check_result(&first.receipt).unwrap(), first.digest);
}
