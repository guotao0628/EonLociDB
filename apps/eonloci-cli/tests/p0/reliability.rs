use super::*;

#[test]
fn verified_transfer_and_legacy_scope() {
    let t = setup();
    let db = t.path();
    let r = call(db, &["query", Q]);
    let id = r["receipt_id"].as_str().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let image = tmp.path().join("backup");
    let dest = tmp.path().join("restored");
    let dst = dest.to_str().unwrap();
    call(db, &["backup", image.to_str().unwrap()]);
    assert_eq!(
        call(&image, &["doctor", "--deep"])["receipt_inventory"],
        "verified"
    );
    err(&image, &["revoke", D], "ACCESS_DENIED");
    let receipt = image.join(format!("{}.receipt", id.replace('-', "")));
    let original = fs::read(&receipt).unwrap();
    fs::remove_file(&receipt).unwrap();
    for cmd in [
        &["doctor", "--deep"][..],
        &["restore", dst],
        &["restore", dst, "--legacy"],
    ] {
        err(&image, cmd, "BACKUP_MISMATCH");
        assert!(!dest.exists());
    }
    fs::write(&receipt, []).unwrap();
    err(&image, &["restore", dst], "BACKUP_MISMATCH");
    assert!(!dest.exists());
    fs::write(&receipt, &original).unwrap();
    let data = image.join("data0");
    let bytes = fs::read(&data).unwrap();
    fs::remove_file(&data).unwrap();
    err(&image, &["restore", dst], "BACKUP_INCOMPLETE");
    fs::write(&data, &bytes).unwrap();
    let mut m = read_json(&image.join("backup.json"));
    m["generation"] = json!(999);
    write_json(&image.join("backup.json"), &m);
    err(&image, &["restore", dst], "BACKUP_MISMATCH");
    assert!(!dest.exists());
    fs::remove_file(image.join("backup.json")).unwrap();
    err(&image, &["restore", dst], "MANIFEST_REQUIRED");
    fs::write(&receipt, []).unwrap();
    err(&image, &["restore", dst, "--legacy"], "BAD_RECEIPT");
    assert!(!dest.exists());
    fs::write(&receipt, original).unwrap();
    assert_eq!(
        call(&image, &["restore", dst, "--legacy"])["verified"],
        false
    );
    err(&image, &["restore", dst, "--legacy"], "DESTINATION_EXISTS");
    assert_eq!(call(&dest, &["verify", id])["verified"], true);
}

#[test]
fn single_metadata_mirror_is_diagnostic_only() {
    for name in ["meta0", "meta1"] {
        let t = setup();
        let db = t.path();
        let file = db.join(name);
        fs::remove_file(&file).unwrap();
        for _ in 0..2 {
            assert_eq!(call(db, &["doctor", "--deep"])["degraded"], true);
            assert_eq!(
                call(db, &["query", Q, "--role", "reader"])["rows"]
                    .as_array()
                    .unwrap()
                    .len(),
                2
            );
            err(db, &["revoke", D], "ACCESS_DENIED");
            fs::write(&file, []).unwrap();
        }
        fs::write(db.join("wal"), b"x").unwrap();
        err(db, &["doctor"], "DEGRADED_WAL");
        fs::write(db.join("wal"), []).unwrap();
        fs::write(db.join(if name == "meta0" { "meta1" } else { "meta0" }), []).unwrap();
        err(db, &["doctor"], "CORRUPT_METADATA");
    }
}

#[test]
fn stale_batch_and_conflicting_stages() {
    let t = setup();
    let db = t.path();
    let rec = call(db, &["query", Q]);
    let dir = tempfile::tempdir().unwrap();
    copy_fixture(dir.path());
    let path = dir.path().join("manifest.json");
    let mut m = read_json(&path);
    let src = dir.path().to_str().unwrap();
    for v in ["v2", "v3"] {
        m["parent"] = json!(V);
        m["version_id"] = json!(v);
        m["batch_id"] = json!(v);
        write_json(&path, &m);
        call(db, &["import", src]);
    }
    call(db, &["publish", "v2"]);
    err(db, &["publish", "v3"], "PARENT_CONFLICT");
    assert_eq!(call(db, &["staged"])[0]["parent_conflict"], true);
    err(
        db,
        &["discard", "v3", "--role", "publisher"],
        "ACCESS_DENIED",
    );
    err(db, &["discard", V], "NOT_STAGED");
    call(db, &["discard", "v3"]);
    err(db, &["discard", "v3"], "VERSION_GONE");
    err(db, &["import", src], "BATCH_REMOVED");
    assert_eq!(call(db, &["staged"]), json!([]));
    call(db, &["drop-version", V]);
    err(db, &["import", FIX], "BATCH_REMOVED");
    err(
        db,
        &["verify", rec["receipt_id"].as_str().unwrap()],
        "VERSION_GONE",
    );
    let deep = call(db, &["doctor", "--deep"]);
    assert_eq!(deep["removed"], 2);
    assert_eq!(deep["version_gone"], 1);
    assert_eq!(deep["receipt_inventory"], "unknown_without_manifest");
    m["parent"] = json!("v2");
    m["version_id"] = json!("v4");
    m["batch_id"] = json!("v4");
    write_json(&path, &m);
    call(db, &["import", src]);
    call(db, &["publish", "v4"]);
    call(db, &["revoke", D]);
    assert_eq!(call(db, &["doctor", "--deep"])["policy_invalid"], 1);
}

#[test]
fn explicitly_contained_periods() {
    let t = setup();
    for (from, until, n) in [
        ("2026-01-01T15:30:00+08:00", "2026-01-01T16:30:00+08:00", 0),
        ("2026-01-01T16:00:00+08:00", "2026-01-01T17:00:00+08:00", 2),
        ("2026-01-01T08:00:00Z", "2026-01-01T09:00:00Z", 2),
        ("2026-01-01T16:00:00+08:00", "2026-01-02T00:00:00+08:00", 2),
    ] {
        let params = json!([D, V, [110, 30, 110.1, 30.1], from, until, 30, 100]).to_string();
        let sql = eonloci_core::SELECT;
        let r = call(t.path(), &["sql", sql, &params]);
        assert_eq!(r["rows"].as_array().unwrap().len(), n);
        let legacy = call(
            t.path(),
            &[
                "sql",
                &sql.replace("period_end <=", "observed_at <"),
                &params,
            ],
        );
        assert_eq!(legacy["digest"], r["digest"]);
        assert!(legacy["compatibility_notice"].is_string());
        call(
            t.path(),
            &["verify", legacy["receipt_id"].as_str().unwrap()],
        );
    }
}

#[test]
fn bounded_import_never_changes_generation() {
    let t = tempfile::tempdir().unwrap();
    let db = t.path();
    let before = call(db, &["init"]);
    for (key, limit, reason) in [
        ("EONLOCI_INPUT_BYTES", "500", "INPUT_BUDGET"),
        ("EONLOCI_IMPORT_BYTES", "1024", "IMPORT_BUDGET"),
        ("EONLOCI_WRITE_BYTES", "8192", "WRITE_SET_FULL"),
    ] {
        let o = cli(db)
            .env(key, limit)
            .args(["import", FIX])
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&o.stderr).contains(reason), "{o:?}");
        assert_eq!(call(db, &["doctor"]), before);
    }
}

#[cfg(debug_assertions)]
#[test]
fn interrupted_delivery_and_write_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("db");
    let img = tmp.path().join("image");
    let dest = tmp.path().join("restored");
    let crash = |db: &Path, stage: &str, args: &[&str]| {
        assert_eq!(
            cli(db)
                .env("EON_TEST_CRASH", stage)
                .args(args)
                .status()
                .unwrap()
                .code(),
            Some(86)
        );
    };
    crash(&db, "init-data", &["init"]);
    err(&db, &["doctor"], "INIT_INCOMPLETE");
    call(&db, &["init"]);
    for stage in ["wal-write", "wal-sync"] {
        let o = cli(&db)
            .env("EON_TEST_IO", stage)
            .args(["import", FIX])
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&o.stderr).contains("IO_INJECTED"));
        assert_eq!(call(&db, &["staged"]), json!([]));
    }
    call(&db, &["import", FIX]);
    call(&db, &["publish", V]);
    let failed = cli(&db)
        .env("EON_TEST_IO", "receipt-sync")
        .args(["query", Q])
        .output()
        .unwrap();
    assert_eq!(failed.status.code(), Some(2));
    crash(&db, "receipt", &["query", Q]);
    assert_eq!(call(&db, &["doctor", "--deep"])["receipts"], 0);
    for stage in ["copy", "validated"] {
        crash(&db, stage, &["backup", img.to_str().unwrap()]);
        assert!(!img.exists());
    }
    call(&db, &["backup", img.to_str().unwrap()]);
    for stage in ["copy", "validated"] {
        crash(&img, stage, &["restore", dest.to_str().unwrap()]);
        assert!(!dest.exists());
    }
    call(&img, &["restore", dest.to_str().unwrap()]);
    assert_eq!(call(&dest, &["doctor", "--deep"])["published"], 1);
}

#[test]
fn every_page_at_block_boundaries() {
    for n in [255, 256, 257, 511, 512, 513] {
        let t = tempfile::tempdir().unwrap();
        let src = tempfile::tempdir().unwrap();
        copy_fixture(src.path());
        let mut csv = String::from(
            "observation_id,station_id,observed_at,period_seconds,rain_mm,unit,quality,source_id\n",
        );
        let mut expected = vec![];
        for i in 0..n {
            let data = if i % 17 == 0 {
                ",mm,missing"
            } else {
                expected.push(format!("{i:04}"));
                "41,mm,valid"
            };
            csv.push_str(&format!(
                "{i:04},B,2026-01-01T16:00:00+08:00,3600,{data},{i}\n"
            ));
        }
        fs::write(src.path().join("observations.csv"), csv).unwrap();
        let query = src.path().join("query.json");
        let mut q = read_json(&query);
        q["limit"] = json!(200);
        write_json(&query, &q);
        let db = t.path();
        call(db, &["init"]);
        call(db, &["import", src.path().to_str().unwrap()]);
        call(db, &["publish", V]);
        call(db, &["doctor", "--deep"]);
        let mut baseline = vec![];
        for plan in ["scan", "time", "space", "both"] {
            let mut r = call(db, &["query", query.to_str().unwrap(), "--plan", plan]);
            let mut actual = vec![];
            let mut pages = vec![];
            loop {
                assert_eq!(r["version_id"], V);
                assert_eq!(r["warnings"], json!([]));
                assert_eq!(r["missing_in_scope"], n - expected.len());
                pages.push(r["digest"].clone());
                for row in r["rows"].as_array().unwrap() {
                    actual.push(row["observation_id"].as_str().unwrap().to_owned());
                }
                assert!(actual.len() <= n);
                let Some(id) = r["next_cursor"].as_str() else {
                    break;
                };
                r = call(db, &["next", id, "--plan", plan]);
            }
            assert_eq!(actual, expected);
            if plan == "scan" {
                baseline = pages
            } else {
                assert_eq!(pages, baseline)
            }
        }
    }
}

#[test]
fn input_size_boundaries_and_total_budget() {
    let t = tempfile::tempdir().unwrap();
    let src = tempfile::tempdir().unwrap();
    copy_fixture(src.path());
    let db = t.path();
    let before = call(db, &["init"]);
    let file = fs::File::create(src.path().join("grid.tif")).unwrap();
    for size in [(64 << 20) - 1, 64 << 20, (64 << 20) + 1] {
        file.set_len(size).unwrap();
        // The aggregate budget stops the probe before decoding the artificial raster.
        let o = cli(db)
            .env("EONLOCI_INPUT_BYTES", (64 << 20).to_string())
            .args(["import", src.path().to_str().unwrap()])
            .output()
            .unwrap();
        let msg = String::from_utf8_lossy(&o.stderr);
        assert!(
            msg.contains(if size > 64 << 20 {
                "INPUT_TOO_LARGE"
            } else {
                "INPUT_BUDGET"
            }),
            "{msg}"
        );
        assert_eq!(call(db, &["doctor"]), before);
    }
}

#[cfg(debug_assertions)]
#[test]
fn uncertain_commit_can_be_retried() {
    let t = tempfile::tempdir().unwrap();
    let db = t.path();
    call(db, &["init"]);
    let o = cli(db)
        .env("EON_TEST_IO", "commit-sync")
        .args(["import", FIX])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2));
    // The full trailer may already be readable after a reported sync failure.
    call(db, &["import", FIX]);
    assert_eq!(call(db, &["staged"]).as_array().unwrap().len(), 1);
    call(db, &["publish", V]);
    assert_eq!(call(db, &["doctor", "--deep"])["published"], 1);
}
