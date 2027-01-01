use super::*;
#[test]
fn studio_cli_contract() {
    let t = tempfile::tempdir().unwrap();
    let db = t.path().join("data");
    let mut s = eonloci_session::Db::local(&db, true).unwrap();
    assert_eq!(s.directory().unwrap()["datasets"], json!([]));
    assert!(eonloci_session::Db::local(&db, false).is_err());
    let id = s.import_publish(&root().join(FIX)).unwrap();
    assert_eq!(id, V);
    assert_eq!(s.import_publish(&root().join(FIX)).unwrap(), id);
    let directory = s.directory().unwrap();
    assert_eq!(directory["columns"].as_array().unwrap().len(), 9);
    assert!(directory["observed_range"][V][0].is_string());
    let r = s.mapped(&fs::read(root().join(Q)).unwrap()).unwrap();
    assert_eq!(s.check_result(&r.receipt).unwrap(), r.digest);
    assert!(s.mapped(b"{}").is_err());
    let mut query: serde_json::Value =
        serde_json::from_slice(&fs::read(root().join(Q)).unwrap()).unwrap();
    query["limit"] = json!(1);
    let first = s.mapped(&serde_json::to_vec(&query).unwrap()).unwrap();
    assert_eq!(first.result["rows"][0]["station_id"], "B");
    let second = s.mapped_next(&first.receipt).unwrap();
    assert_eq!(second.result["rows"][0]["station_id"], "C");
    assert_eq!(s.check_result(&second.receipt).unwrap(), second.digest);
    assert!(s.mapped_next(&second.receipt).is_err());
    assert_eq!(s.mapped_replay(&first.receipt).unwrap().png, first.png);
    drop(s);
    assert_eq!(
        call(&db, &["next", &first.receipt])["digest"],
        second.digest
    );
    assert_eq!(directory, call(&db, &["directory"]));
    assert_eq!(directory["datasets"], call(&db, &["catalog"]));
    let page = call(&db, &["query", Q]);
    assert_eq!(page["digest"], r.digest);
    assert_eq!(page["rows"], r.result["rows"]);
    assert_eq!(call(&db, &["verify", &r.receipt])["verified"], true);
    let image = t.path().join("output.png");
    call(&db, &["map", Q, image.to_str().unwrap()]);
    assert_eq!(fs::read(image).unwrap(), r.png);
    call(&db, &["revoke", D]);
    assert_eq!(call(&db, &["directory"])["datasets"], json!([]));
    let mut locked = eonloci_session::Db::local(&db, false).unwrap();
    assert!(locked.mapped_next(&first.receipt).is_err());
    assert!(locked.mapped_replay(&first.receipt).is_err());
    drop(locked);
    err(&db, &["verify", &r.receipt], "ACCESS_DENIED");
}

#[test]
fn studio_sql_projection_contract() {
    use eonloci_session::{Db, local::Statement};
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("data");
    let file = "fixtures/studio-select.json";
    let mut stmt = Statement::read(&root().join(file)).unwrap();
    let mut s = Db::local(&db, true).unwrap();
    s.import_publish(&root().join(FIX)).unwrap();
    let first = s.mapped_sql(&stmt).unwrap();
    assert_eq!(first.fields, ["station_id", "rain_mm"]);
    assert_eq!(first.result["rows"][0].as_object().unwrap().len(), 2);
    assert_eq!(first.result["rows"][0]["station_id"], "B");
    let second = s.mapped_next(&first.receipt).unwrap();
    assert_eq!(second.result["rows"][0]["station_id"], "C");
    assert_eq!(second.fields, first.fields);
    assert_eq!(
        s.mapped_replay(&first.receipt).unwrap().result,
        first.result
    );
    assert_eq!(s.check_result(&second.receipt).unwrap(), second.digest);
    assert_ne!(first.png, second.png);
    let sorted = s
        .sorted(
            &second.receipt,
            eonloci_session::local::Order {
                field: "rain_mm".into(),
                descending: false,
            },
        )
        .unwrap();
    assert_eq!(sorted.result["rows"][0]["station_id"], "C");
    let last = s.mapped_next(&sorted.receipt).unwrap();
    assert_eq!(last.result["rows"][0]["station_id"], "B");
    assert_eq!(s.check_result(&last.receipt).unwrap(), last.digest);
    assert!(
        s.sorted(
            &first.receipt,
            eonloci_session::local::Order {
                field: "point".into(),
                descending: true
            }
        )
        .is_err()
    );
    let out = tmp.path().join("两站.jsonl");
    let stop = std::sync::atomic::AtomicBool::new(true);
    assert!(
        s.export_receipt(&second.receipt, &out, 2, &stop)
            .unwrap_err()
            .to_string()
            .contains("CANCELLED")
    );
    stop.store(false, std::sync::atomic::Ordering::Release);
    assert!(
        s.export_receipt(&second.receipt, &out, 1, &stop)
            .unwrap_err()
            .to_string()
            .contains("EXPORT_LIMIT")
    );
    assert!(!out.exists());
    let report = s.export_receipt(&second.receipt, &out, 2, &stop).unwrap();
    assert_eq!(report.emitted, 2);
    assert_eq!(report.fields, first.fields);
    let rows: Vec<Value> = fs::read_to_string(&out)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(
        rows,
        [
            first.result["rows"][0].clone(),
            second.result["rows"][0].clone()
        ]
    );
    assert_eq!(report.sha256, digest(&fs::read(&out).unwrap()));
    assert!(s.export_receipt(&first.receipt, &out, 2, &stop).is_err());
    assert_eq!(report.sha256, digest(&fs::read(&out).unwrap()));
    stmt.params[5] = json!(999);
    let empty = s.mapped_sql(&stmt).unwrap();
    assert_eq!(empty.result["rows"], json!([]));
    let none = tmp.path().join("empty.jsonl");
    assert_eq!(
        s.export_receipt(&empty.receipt, &none, 1, &stop)
            .unwrap()
            .emitted,
        0
    );
    assert_eq!(fs::metadata(none).unwrap().len(), 0);
    assert_eq!(s.check_result(&empty.receipt).unwrap(), empty.digest);
    stmt.params[6] = json!("not a limit");
    assert!(s.mapped_sql(&stmt).is_err());
    stmt.params[6] = json!(1);
    stmt.sql.push_str("; DELETE FROM observations");
    assert!(s.mapped_sql(&stmt).is_err());
    drop(s);
    let resort = tmp.path().join("sorted.jsonl");
    call(
        &db,
        &[
            "export-receipt",
            &last.receipt,
            resort.to_str().unwrap(),
            "2",
        ],
    );
    let rows: Vec<Value> = fs::read_to_string(resort)
        .unwrap()
        .lines()
        .map(|v| serde_json::from_str(v).unwrap())
        .collect();
    assert_eq!(
        rows,
        [
            second.result["rows"][0].clone(),
            first.result["rows"][0].clone()
        ]
    );
    assert_eq!(call(&db, &["next", &sorted.receipt])["digest"], last.digest);
    assert_eq!(call(&db, &["verify", &last.receipt])["verified"], true);
    let cli = call(&db, &["sql-file", file]);
    assert_eq!(cli["digest"], first.digest);
    assert_eq!(cli["rows"], first.result["rows"]);
    assert_eq!(
        call(&db, &["next", &first.receipt])["digest"],
        second.digest
    );
    assert_eq!(
        call(&db, &["verify", &second.receipt])["result"],
        second.result
    );
    let bad = tmp.path().join("bad.json");
    fs::write(&bad, vec![b' '; 65537]).unwrap();
    assert!(
        Statement::read(&bad)
            .unwrap_err()
            .to_string()
            .contains("STATEMENT_TOO_LARGE")
    );
    call(&db, &["revoke", D]);
    let mut s = Db::local(&db, false).unwrap();
    let denied = tmp.path().join("denied.jsonl");
    assert!(
        s.export_receipt(&second.receipt, &denied, 10, &stop)
            .is_err()
    );
    assert!(!denied.exists());
    assert!(s.check_result(&second.receipt).is_err());
    assert!(s.mapped_next(&first.receipt).is_err());
}
