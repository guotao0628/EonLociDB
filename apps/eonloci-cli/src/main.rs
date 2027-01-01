mod output;
use anyhow::{Context, Result, bail, ensure};
use eonloci_connect::{batch, load};
use eonloci_core::Plan;
use eonloci_domain::model::*;
use eonloci_engine::Store;
use eonloci_session::*;
use serde_json::{Value, json};

use std::{
    env,
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
};
fn print_json(v: Value) -> Result<()> {
    let t = std::time::Instant::now();
    let mut out = std::io::stdout().lock();
    serde_json::to_writer(&mut out, &v)?;
    writeln!(out)?;
    out.flush()?;
    if std::env::var("EONLOCI_TIMING").as_deref() == Ok("1") {
        eprintln!("{}", json!({"json_output_us":t.elapsed().as_micros()}));
    }
    Ok(())
}
fn read_query(p: &str) -> Result<QueryV1> {
    Ok(serde_json::from_slice(&load(Path::new(p))?)?)
}
fn example() -> Result<String> {
    let mut data = vec![];
    for line in include_str!("../../../fixtures/rain/observations.csv")
        .lines()
        .skip(1)
    {
        let cols: Vec<_> = line.split(',').collect();
        let station = cols[1].chars().next().unwrap();
        let [lon, lat] = include_str!("../../../fixtures/rain/stations.csv")
            .lines()
            .skip(1)
            .find(|l| l.starts_with(station))
            .context("MISSING_STATION")?
            .split(',')
            .skip(1)
            .map(|x| x.parse::<f64>().unwrap())
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        data.push(eonloci_domain::Reading {
            station,
            cell: [
                ((lon - 110.) * 100.).round() as i32,
                ((lat - 30.) * 100.).round() as i32,
            ],
            hour: cols[2][11..13].parse()?,
            rain_mm: cols[4].parse().ok(),
        });
    }
    let mut hits = eonloci_domain::Query {
        x: 0..=10,
        y: 0..=10,
        hour: 16,
        above_mm: 30,
    }
    .select(&data);
    hits.sort_by_key(|(r, _)| r.station);
    Ok(hits
        .iter()
        .map(|(r, v)| format!("{} {:02}:00 {v} mm", r.station, r.hour))
        .collect::<Vec<_>>()
        .join("\n"))
}
fn execute() -> Result<()> {
    let mut db = env::var_os("EONLOCI_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|| "data/local".into());
    if env::args().nth(1).as_deref() == Some("--version") {
        println!("EonLociDB {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let mut args = env::args().skip(1);
    let mut pos = vec![];
    let mut role = Role::Admin;
    let mut plan = Plan::Both;
    let mut auto = false;
    let mut csv = false;
    let mut dry = false;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--db" => db = args.next().context("DB_PATH")?.into(),
            "--role" => {
                role = match args.next().as_deref() {
                    Some("admin") => Role::Admin,
                    Some("publisher") => Role::Publisher,
                    Some("reader") => Role::Reader,
                    _ => bail!("INVALID_ROLE"),
                }
            }
            "--plan" => {
                plan = match args.next().as_deref() {
                    Some("auto") => {
                        auto = true;
                        Plan::Both
                    }
                    Some("time") => Plan::Time,
                    Some("space") => Plan::Space,
                    Some("scan") => Plan::Scan,
                    Some("both") => Plan::Both,
                    _ => bail!("INVALID_PLAN"),
                }
            }
            "--csv" => csv = true,
            "--json" => {}
            "--dry-run" => dry = true,
            _ => pos.push(a),
        }
    }
    let cmd = pos.first().map(String::as_str).unwrap_or("help");
    let arg = |i: usize| pos.get(i).map(String::as_str).context("MISSING_ARGUMENT");
    ensure!(!dry || cmd == "import", "INVALID_DRY_RUN");
    if matches!(cmd, "--version" | "-V") {
        println!("EonLociDB {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if cmd == "series" {
        ensure!(role == Role::Admin, "ACCESS_DENIED");
        return print_json(series::command(&db, &pos[1..])?);
    }
    if cmd == "example" {
        ensure!(pos.len() == 1, "BAD_ARGUMENT");
        println!("{}", example()?);
        return Ok(());
    }
    if matches!(cmd, "help" | "--help") {
        println!("eonloci-cli [--db DIR] [--role admin|publisher|reader] COMMAND
series help | example | init | migrate | doctor [--deep] | backup DEST | restore DEST [--legacy]
import DIR [--dry-run] | publish VERSION | switch VERSION | catalog [QUERY] | describe VERSION
query QUERY [--plan auto|scan|space|time|both] [--csv] | next RECEIPT | verify RECEIPT
sql SELECT PARAMS_JSON | map QUERY FILE.png | geojson QUERY FILE.geojson
export QUERY FILE.csv|FILE.geojson MAX_ROWS
receipts | retain ID | unretain ID | prune DAYS [--apply]
sample VERSION LONGITUDE LATITUDE | reindex VERSION | revoke DATASET | grant DATASET | drop-version VERSION | staged | discard VERSION");
        return Ok(());
    }
    if cmd == "import" && dry {
        let s = batch(Path::new(arg(1)?))?;
        return print_json(
            json!({"dry_run":true,"observations":s.observations.len(),"digest":s.source_digest}),
        );
    }
    if cmd == "restore" {
        ensure!(role == Role::Admin, "ACCESS_DENIED");
        ensure!(
            pos.len() == 2 || (pos.len() == 3 && arg(2)? == "--legacy"),
            "BAD_ARGUMENT"
        );
        let (generation, verified) = Store::restore(&db, Path::new(arg(1)?), pos.len() == 3)?;
        return print_json(
            json!({"generation":generation,"verified":verified,"scope":if verified{"manifest"}else{"legacy_files_only"}}),
        );
    }
    if cmd == "init" {
        ensure!(role == Role::Admin, "ACCESS_DENIED");
        Store::create(&db)?;
    }
    let opened = std::time::Instant::now();
    let mut d = Db::open(
        &db,
        role,
        matches!(
            cmd,
            "query"
                | "sql"
                | "verify"
                | "next"
                | "map"
                | "geojson"
                | "sample"
                | "catalog"
                | "describe"
                | "export"
                | "receipts"
                | "prune"
                | "retain"
                | "unretain"
                | "backup"
                | "publish"
                | "switch"
                | "grant"
                | "revoke"
        ),
    )?;
    if cmd == "doctor" && pos.len() > 1 {
        ensure!(role == Role::Admin, "ACCESS_DENIED");
        ensure!(pos.len() == 2 && arg(1)? == "--deep", "BAD_ARGUMENT");
        return print_json(d.deep()?);
    }
    role = d.store.role;
    if matches!(cmd, "init" | "migrate") {
        d.migrate()?
    }
    if matches!(cmd, "init" | "migrate" | "doctor") {
        return print_json(
            json!({"degraded":d.store.degraded,"engine":"EonLociDB","format":1,"schema":d.dir.schema,"generation":d.store.generation,"history":d.dir.history,"page_bytes":8192}),
        );
    }
    ensure!(d.dir.schema == 1, "MIGRATION_REQUIRED");
    match cmd {
        "import" => {
            let (s, staged, spill) = d.import(Path::new(arg(1)?))?;
            print_json(
                json!({"new":staged,"spill_bytes":spill,"encoded_pages":d.store.encoded_pages,"dirty_pages":d.store.dirty_pages,"wal_bytes":d.store.wal_bytes,"data_bytes_written":d.store.data_bytes_written,"batch":s.manifest.batch_id,"version_id":s.manifest.version_id,"digest":s.source_digest}),
            )
        }
        "publish" | "switch" => {
            let v = arg(1)?;
            d.publish(v, cmd == "switch")?;
            print_json(
                json!({"version_id":v,"generation":d.store.generation,"published":true,"source_bytes":d.store.commit_source_bytes,"syncs":d.store.commit_syncs,"encoded_pages":d.store.encoded_pages,"dirty_pages":d.store.dirty_pages,"wal_bytes":d.store.wal_bytes,"data_bytes_written":d.store.data_bytes_written}),
            )
        }
        "reindex" => {
            let changed = d.reindex(arg(1)?)?;
            print_json(
                json!({"rebuilt":true,"changed":changed,"encoded_pages":d.store.encoded_pages,"dirty_pages":d.store.dirty_pages,"wal_bytes":d.store.wal_bytes,"data_bytes_written":d.store.data_bytes_written}),
            )
        }
        "export" => output::export(&mut d, read_query(arg(1)?)?, arg(2)?, arg(3)?.parse()?),
        "receipts" => print_json(d.receipt_report(30, false)?),
        "prune" => {
            ensure!(
                pos.len() == 2 || (pos.len() == 3 && arg(2)? == "--apply"),
                "BAD_ARGUMENT"
            );
            print_json(d.receipt_report(arg(1)?.parse()?, pos.len() == 3)?)
        }
        "retain" | "unretain" => {
            d.retain_receipt(arg(1)?, cmd == "retain")?;
            print_json(json!({"retained":cmd=="retain"}))
        }
        "staged" => print_json(d.staged()?),
        "drop-version" | "discard" => {
            d.remove(arg(1)?, cmd == "discard")?;
            print_json(json!({"removed":true,"reclaimed_bytes":d.store.reclaimed_bytes}))
        }
        "grant" | "revoke" => {
            d.admin()?;
            let dataset = arg(1)?;
            if cmd == "grant" {
                d.dir.revoked.remove(dataset);
            } else {
                d.dir.revoked.insert(dataset.into());
            }
            d.dir.policy += 1;
            d.save()?;
            print_json(
                json!({"policy":d.dir.policy,"encoded_pages":d.store.encoded_pages,"dirty_pages":d.store.dirty_pages,"wal_bytes":d.store.wal_bytes,"data_bytes_written":d.store.data_bytes_written}),
            )
        }
        "backup" => {
            d.store.backup(Path::new(arg(1)?))?;
            print_json(json!({"generation":d.store.generation,"verified":true}))
        }
        "catalog" => {
            let query = pos.get(1).map(|p| read_query(p)).transpose()?;
            if let Some(q) = &query {
                q.validate()?;
            }
            let mut items = vec![];
            for (dataset, v) in &d.dir.current.clone() {
                if d.allowed(dataset).is_err() {
                    continue;
                }
                if query.as_ref().is_some_and(|q| q.dataset_id != *dataset) {
                    continue;
                }
                let version = query
                    .as_ref()
                    .and_then(|q| q.version_id.as_ref())
                    .unwrap_or(v);
                let (s, count) = d.metadata(version, true)?;
                ensure!(s.manifest.dataset_id == *dataset, "VERSION_GONE");
                let mut item = eonloci_catalog::describe(
                    &s,
                    query.as_ref().and_then(|q| q.area.bbox),
                    query.as_ref().map(|q| &q.time),
                );
                item["observations"] = json!(count);
                items.push(item)
            }
            print_json(json!(items))
        }
        "describe" => {
            let (s, count) = d.metadata(arg(1)?, true)?;
            let mut item = eonloci_catalog::describe(&s, None, None);
            item["observations"] = json!(count);
            print_json(item)
        }
        "sample" => {
            let (s, _) = d.metadata(arg(1)?, false)?;
            let r = s.raster.context("MISSING_ASSET")?;
            let value = r.sample([arg(2)?.parse()?, arg(3)?.parse()?])?;
            print_json(
                json!({"value":value,"unit":r.spec.unit,"asset":r.spec.asset_id,"version_id":s.manifest.version_id,"time":r.spec.time,"nodata":value.is_none()}),
            )
        }
        "query" | "sql" | "verify" | "next" | "map" | "geojson" => {
            let mut offset = 0;
            let mut after = None;
            let mut expected = None;
            let mut fields = Vec::new();
            let mut legacy = false;
            let mut q = match cmd {
                "verify" | "next" => {
                    let receipt = d.receipt(arg(1)?, cmd == "next")?;
                    if cmd == "verify" {
                        expected = Some(receipt.digest.clone());
                        offset = receipt.offset;
                        after = receipt.after;
                    } else {
                        after = receipt.last;
                        offset = receipt.next.context("INVALID_CURSOR")?
                    }
                    fields = receipt.fields.clone();
                    receipt.query.clone()
                }
                "sql" => {
                    let (query, projection, old) =
                        eonloci_core::bind_with_semantics(arg(1)?, arg(2)?)?;
                    legacy = old;
                    fields = projection;
                    query
                }
                _ => read_query(arg(1)?)?,
            };
            let open_us = opened.elapsed().as_micros();
            let Execution {
                snapshot: s,
                mut page,
                stats,
                loaded,
                metrics,
                zoned,
            } = d.query(&mut q, plan, auto, offset, after.as_ref())?;
            let mut projected = serde_json::to_value(&page)?;
            if !fields.is_empty() {
                ensure!(!csv, "PROJECTION_REQUIRES_JSON");
                for row in projected["rows"].as_array_mut().context("INVALID_ROWS")? {
                    row.as_object_mut()
                        .context("INVALID_ROW")?
                        .retain(|k, _| fields.contains(k));
                }
            }
            let digest = if fields.is_empty() {
                hash(&page)?
            } else {
                hash(&projected)?
            };
            if let Some(v) = expected {
                ensure!(digest == v, "REPLAY_MISMATCH");
                return print_json(json!({"verified":true,"digest":digest,"result":projected}));
            }
            if matches!(cmd, "map" | "geojson") {
                let bytes = if cmd == "map" {
                    eonloci_maps::render(&s, &page, &q)?
                } else {
                    serde_json::to_vec(&eonloci_maps::geojson(&page))?
                };
                output::single(arg(2)?, &bytes)?;
                return print_json(
                    json!({"matched":stats.matched,"emitted":page.rows.len(),"truncated":page.truncated,"area":q.area,"time":q.time,"bytes":bytes.len(),"version_id":page.version_id,"digest":digest}),
                );
            }
            if csv {
                std::io::stdout().write_all(&eonloci_connect::csv_page(&page)?)?;
                eprintln!(
                    "{}",
                    json!({"area":q.area,"time":q.time,"version_id":page.version_id,"matched":stats.matched,"emitted":page.rows.len(),"truncated":page.truncated})
                );
                return Ok(());
            }
            let receipt_time = std::time::Instant::now();
            let mut id = None;
            let next = page.truncated.then_some(offset + q.limit);
            if role != Role::Reader {
                id = Some(d.record(&page, q, offset, after, fields, digest.clone())?)
            } else {
                page.warnings.push("READ_ONLY_NO_RECEIPT".into())
            }
            let sync_us = receipt_time.elapsed().as_micros();
            let mut out = projected;
            if cmd == "sql" {
                out["time_semantics"] = json!("full_period");
                if legacy {
                    out["compatibility_notice"] = json!(
                        "Legacy observed_at upper bound includes only full periods. Use period_end <= $5."
                    );
                }
            }
            out["warnings"] = json!(page.warnings);
            out["digest"] = json!(digest);
            out["receipt_id"] = json!(id);
            out["next_cursor"] = json!(next.and(id));
            out["stats"] = json!(stats);
            out["stats"]["database_pages"] = json!(d.store.total_pages);
            out["stats"]["zone_pruning"] = json!(zoned);
            out["stats"]["cache_evictions"] = json!(d.store.evictions());
            let (capacity, sequential) = d.store.buffer_stats();
            out["stats"]["buffer_pages"] = json!(capacity);
            out["stats"]["sequential_reads"] = json!(sequential);
            out["stats"]["cache_hits"] = json!(d.store.hits());
            out["stats"]["loaded_rows"] = json!(loaded);
            out["stats"]["operators"] = json!([{"name":"load_snapshot","pages":d.store.pages_read,"micros":open_us},{"name":"access","pages":0,"input":stats.input,"output":stats.candidates,"micros":stats.access_us},{"name":"predicate","pages":0,"rejected":stats.candidates-stats.matched,"micros":stats.predicate_us},{"name":"order_limit","pages":0,"output":out["rows"].as_array().map_or(0,Vec::len),"micros":stats.order_us}]);
            out["request_id"] = json!(uuid::Uuid::new_v4().to_string());
            out["stats"]["execution"] = metrics;
            out["stats"]["receipt_us"] = json!(sync_us);
            out["stats"]["before_output_us"] = json!(opened.elapsed().as_micros());
            out["stats"]["open_us"] = json!(open_us);
            print_json(out)
        }
        _ => bail!("UNKNOWN_COMMAND"),
    }
}
fn main() -> ExitCode {
    let t = std::time::Instant::now();
    let result = execute();
    if std::env::var("EONLOCI_TIMING").as_deref() == Ok("1") {
        eprintln!("{}", json!({"cli_us":t.elapsed().as_micros()}));
    }
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            let message = if let Some(io) = e.downcast_ref::<std::io::Error>() {
                format!("IO_{:?}", io.kind())
            } else {
                format!("{e:#}")
            };
            eprintln!("{}", json!({"error":message}));
            ExitCode::from(2)
        }
    }
}
#[test]
fn reference_result() {
    assert_eq!(example().unwrap(), "B 16:00 46 mm\nC 16:00 32 mm")
}
