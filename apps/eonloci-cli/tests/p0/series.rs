use super::*;
use eonloci_session::series::{Query, Server, question};
use std::sync::atomic::AtomicBool;
const ROWS: &str = "fixtures/series/rows.jsonl";
const PLAN: &str = "fixtures/series/query.json";
fn demo() -> TempDir {
    let d = setup();
    call(d.path(), &["series", "append", ROWS]);
    d
}
fn plan() -> Query {
    serde_json::from_value(read_json(&root().join(PLAN))).unwrap()
}
#[test]
fn aggregates_and_replay() {
    let d = demo();
    let db = d.path();
    let r = call(db, &["series", "query", PLAN]);
    assert_eq!(r["matched"], 3);
    assert_eq!(r["groups"][0]["missing"], 1);
    assert_eq!(r["groups"][0]["mean"], 12.25);
    assert_eq!(r["groups"][1]["sum"], -2.0);
    let file = db.join("evidence");
    let p = file.to_str().unwrap();
    write_json(&file, &r);
    let out = db.join("slice");
    let target = out.to_str().unwrap();
    assert_eq!(call(db, &["series", "export", PLAN, target]), r);
    let other = setup();
    call(other.path(), &["series", "append", target]);
    assert_eq!(call(other.path(), &["series", "query", PLAN]), r);
    assert!(fs::read_to_string(out).unwrap().contains("+08:00"));
    call(db, &["series", "append", ROWS]);
    call(db, &["series", "compact"]);
    assert_eq!(call(db, &["series", "verify", p]), r);
    let mut altered = r;
    altered["matched"] = json!(2);
    write_json(&file, &altered);
    err(db, &["series", "verify", p], "REPLAY_MISMATCH");
    let bad = fs::read_to_string(root().join(ROWS))
        .unwrap()
        .replace("degC", "mm");
    fs::write(&file, bad).unwrap();
    err(db, &["series", "append", p], "UNIT_OR_PERIOD");
    assert_eq!(call(db, &["series", "info"])["rows"], 12);
}
#[test]
fn scoped_service_and_limits() {
    let d = demo();
    let s = Server::open(d.path()).unwrap();
    let key = s.issue("test", "basin", 1000).unwrap();
    let a = s.connect(key).unwrap();
    let b = s.connect(key).unwrap();
    let mut q = plan();
    let stop = AtomicBool::new(false);
    assert_eq!(a.describe().unwrap()["dataset"], "basin");
    assert_eq!(a.explain(&q).unwrap()["candidate_rows"], 6);
    let r = a.query(&q, &stop).unwrap();
    assert_eq!(b.replay(&r).unwrap(), r);
    let mut cursor = a.cursor(&q).unwrap();
    assert!(b.next(&mut cursor).unwrap().is_some());
    q.dataset = "other".into();
    assert!(a.query(&q, &stop).is_err());
    q = plan();
    q.budget = 1001;
    assert!(a.query(&q, &stop).is_err());
    q.budget = 2;
    assert!(a.query(&q, &stop).is_err());
    q = plan();
    assert!(a.query(&q, &AtomicBool::new(true)).is_err());
    q.until = "2026-01-01T01:00:00Z".into();
    assert_eq!(a.query(&q, &stop).unwrap()["matched"], 2);
    q.area = [1., 2., 3., 4.];
    assert_eq!(a.query(&q, &stop).unwrap()["matched"], 0);
    q = plan();
    q.bucket = 0;
    assert!(a.query(&q, &stop).is_err());
    q = plan();
    q.from = "2026-01-01T00:00:00.1Z".into();
    assert!(a.query(&q, &stop).is_err());
    let reader = a.clone();
    let handle =
        std::thread::spawn(move || reader.query(&plan(), &AtomicBool::new(false)).unwrap());
    s.rebuild(false).unwrap();
    assert_eq!(handle.join().unwrap()["groups"], r["groups"]);
    assert_eq!(a.replay(&r).unwrap(), r);
    q = plan();
    let mut cursor = a.cursor(&q).unwrap();
    s.revoke(key).unwrap();
    assert!(
        a.query(&q, &stop).is_err()
            && b.next(&mut cursor).is_err()
            && a.export(&q, &mut vec![]).is_err()
            && b.replay(&r).is_err()
            && s.connect(key).is_err()
    );
    assert!(
        fs::read_to_string(d.path().join("series.audit"))
            .unwrap()
            .contains("\"ok\":false")
    );
}
#[test]
fn labelled_terms() {
    let d = demo();
    let s = Server::open(d.path()).unwrap();
    let c = s.connect(s.issue("local", "basin", 1000).unwrap()).unwrap();
    let stop = AtomicBool::new(false);
    for (metric, period, terms, total) in [
        (
            "temperature",
            0,
            ["气温", "temperature", "air temperature"],
            3,
        ),
        ("flow", 0, ["流量", "flow", "discharge"], 1),
        ("rain", 3600, ["降雨量", "rainfall", "precipitation"], 1),
        ("rain", 900, ["降雨", "rain", "rainfall"], 1),
    ] {
        let mut q = plan();
        q.seconds = period;
        q = question(metric, q).unwrap();
        let exact = c.query(&q, &stop).unwrap();
        assert_eq!(exact["matched"], total);
        for text in terms {
            let mut typed = question(text, q.clone()).unwrap();
            assert_eq!(c.query(&typed, &stop).unwrap(), exact);
            typed.concept = Some(text.into());
            let r = c.query(&typed, &stop).unwrap();
            assert_eq!(r["source_digest"], exact["source_digest"]);
            assert_eq!(r["approximate"], false);
        }
    }
    assert!(question("weather", plan()).is_err());
    assert!(question("降雨", plan()).is_err());
}
#[test]
fn grid_and_points() {
    let d = demo();
    let db = d.path();
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path().join("vault");
    let v = vault.to_str().unwrap();
    call(db, &["series", "grid", "old", "fixtures/series/first.json"]);
    call(db, &["series", "grid", "new", "fixtures/series/last.json"]);
    let compare = ["series", "compare", "old", "new", "0"];
    let result = call(db, &compare);
    assert_eq!(result["values"], json!([false, true, null, true]));
    err(
        db,
        &["series", "compare", "new", "old", "0"],
        "GRID_MISMATCH",
    );
    let point = call(db, &["series", "checkpoint", v]);
    let stamp = &point["point"].as_str().unwrap()[..20];
    call(db, &["series", "append", ROWS]);
    let second = call(db, &["series", "checkpoint", v]);
    assert!(second["bytes"].as_u64().unwrap() < point["bytes"].as_u64().unwrap());
    let dst = dir.path().join("restore");
    call(&vault, &["series", "recover", dst.to_str().unwrap(), stamp]);
    assert_eq!(call(&dst, &["series", "info"])["rows"], 6);
    assert_eq!(call(&dst, &compare), result);
    let snapshot = read_json(&vault.join(second["point"].as_str().unwrap()));
    let object = vault.join(snapshot["files"]["series.head"][1].as_str().unwrap());
    fs::write(object, "corrupt").unwrap();
    let dst = dir.path().join("failed");
    err(
        &vault,
        &[
            "series",
            "recover",
            dst.to_str().unwrap(),
            "99999999999999999999",
        ],
        "CHECKPOINT_MISMATCH",
    );
    assert!(!dst.exists())
}
#[test]
#[cfg(debug_assertions)]
fn interrupted_series() {
    let d = demo();
    let db = d.path();
    let r = call(db, &["series", "query", PLAN]);
    let status = cli(db)
        .args(["series", "append", ROWS])
        .env("EON_TEST_CRASH", "series")
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(86));
    assert_eq!(call(db, &["series", "query", PLAN]), r)
}
