use super::*;
use tempfile::NamedTempFile;

fn temporary(dest: &Path) -> Result<NamedTempFile> {
    ensure!(!dest.try_exists()?, "DESTINATION_EXISTS");
    Ok(NamedTempFile::new_in(
        dest.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )?)
}
fn publish(tmp: NamedTempFile, dest: &Path) -> Result<()> {
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(dest)?;
    Ok(())
}
pub fn single(file: &str, bytes: &[u8]) -> Result<()> {
    let dest = Path::new(file);
    let mut tmp = temporary(dest)?;
    tmp.write_all(bytes)?;
    publish(tmp, dest)
}
pub fn export(db: &mut Db, mut q: QueryV1, file: &str, limit: usize) -> Result<()> {
    let dest = Path::new(file);
    let geo = match dest.extension().and_then(|v| v.to_str()) {
        Some("csv") => false,
        Some("geojson") => true,
        _ => bail!("EXPORT_FORMAT"),
    };
    ensure!(limit > 0, "EXPORT_LIMIT");
    let mut tmp = temporary(dest)?;
    let mut emitted = 0;
    let mut after = None;
    q.limit = 1000;
    let mut out = std::io::BufWriter::new(tmp.as_file_mut());
    let total = loop {
        let Execution { page, stats, .. } =
            db.query(&mut q, Plan::Both, true, 0, after.as_ref())?;
        ensure!(stats.matched <= limit, "EXPORT_LIMIT");
        if geo {
            if emitted == 0 {
                write!(
                    out,
                    "{{\"type\":\"FeatureCollection\",\"version_id\":{},\"matched\":{},\"truncated\":false,\"features\":[",
                    json!(page.version_id),
                    stats.matched
                )?;
            }
            let collection = eonloci_maps::geojson(&page);
            for f in collection["features"].as_array().context("BAD_FEATURES")? {
                if emitted != 0 {
                    out.write_all(b",")?
                }
                serde_json::to_writer(&mut out, f)?;
                emitted += 1;
            }
        } else {
            let bytes = eonloci_connect::csv_page(&page)?;
            let first = if emitted == 0 {
                0
            } else {
                bytes
                    .iter()
                    .position(|&b| b == b'\n')
                    .context("BAD_HEADER")?
                    + 1
            };
            out.write_all(&bytes[first..])?;
            emitted += page.rows.len();
        }
        if cfg!(debug_assertions) && std::env::var("EON_TEST_IO").as_deref() == Ok("export") {
            bail!("IO_INJECTED")
        }
        if !page.truncated {
            break stats.matched;
        }
        after = Some(eonloci_core::row_key(
            page.rows.last().context("EMPTY_CURSOR")?,
        ));
    };
    ensure!(total == emitted, "EXPORT_MISMATCH");
    if geo {
        out.write_all(b"]}")?
    }
    out.flush()?;
    drop(out);
    publish(tmp, dest)?;
    print_json(
        json!({"version_id":q.version_id,"area":q.area,"time":q.time,"matched":total,"emitted":emitted,"truncated":false}),
    )
}
