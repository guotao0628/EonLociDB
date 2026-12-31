//! Bounded batch import. No writes during validation.
mod runs;
pub use runs::Runs;
use sha2::{Digest, Sha256};
struct Input {
    file: File,
    hash: Sha256,
    bytes: u64,
}
impl Read for Input {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.file.read(buf)?;
        self.bytes += n as u64;
        if self.bytes > FILE_LIMIT {
            return Err(std::io::Error::other("INPUT_TOO_LARGE"));
        }
        self.hash.update(&buf[..n]);
        Ok(n)
    }
}
use anyhow::{Context, Result, ensure};
use eonloci_domain::model::*;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashSet},
    fs::File,
    io::{Cursor, Read},
    path::Path,
};
use tiff::{
    decoder::{Decoder, DecodingResult},
    tags::Tag,
};
#[derive(Deserialize)]
struct Station {
    station_id: String,
    lon: f64,
    lat: f64,
}
#[derive(Deserialize)]
struct Observation {
    observation_id: String,
    station_id: String,
    observed_at: Time,
    period_seconds: u32,
    rain_mm: Option<String>,
    unit: String,
    quality: String,
    source_id: String,
}
#[derive(Deserialize)]
struct Revision {
    region_id: String,
    revision: String,
    valid_from: Time,
    valid_until: Option<Time>,
}
pub fn load(path: &Path) -> Result<Vec<u8>> {
    let mut bytes = vec![];
    File::open(path)?
        .take(64 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= 64 * 1024 * 1024, "INPUT_TOO_LARGE");
    Ok(bytes)
}
fn raster(data: &[u8], spec: AssetSpec) -> Result<Raster> {
    spec.time.validate()?;
    ensure!(
        spec.unit == "mm" && !spec.asset_id.is_empty() && !spec.license.is_empty(),
        "ASSET_METADATA"
    );
    let mut d = Decoder::new(Cursor::new(data))?;
    let (width, height) = d.dimensions()?;
    ensure!(
        width > 0 && height > 0 && u64::from(width) * u64::from(height) <= 4_000_000,
        "RASTER_SIZE"
    );
    let keys = d.get_tag_u16_vec(Tag::GeoKeyDirectoryTag)?;
    ensure!(
        keys.len() >= 4
            && keys[3] as usize * 4 + 4 == keys.len()
            && keys[4..].as_chunks::<4>().0.contains(&[2048, 0, 1, 4326])
            && !keys[4..]
                .as_chunks::<4>()
                .0
                .iter()
                .any(|s| s[0] == 3072 || (s[0] == 1025 && s[3] != 1)),
        "UNSUPPORTED_SRID"
    );
    let scale = d.get_tag_f64_vec(Tag::ModelPixelScaleTag)?;
    let tie = d.get_tag_f64_vec(Tag::ModelTiepointTag)?;
    ensure!(
        scale.len() == 3
            && tie.len() == 6
            && scale[0] > 0.
            && scale[1] > 0.
            && d.find_tag(Tag::ModelTransformationTag)?.is_none(),
        "UNSUPPORTED_TRANSFORM"
    );
    let w = tie[3] - tie[0] * scale[0];
    let n = tie[4] + tie[1] * scale[1];
    let bbox = [
        w,
        n - height as f64 * scale[1],
        w + width as f64 * scale[0],
        n,
    ];
    bounds(bbox)?;
    let nodata = d
        .get_tag_ascii_string(Tag::GdalNodata)?
        .trim_end_matches('\0')
        .parse()?;
    let pixels = match d.read_image()? {
        DecodingResult::U16(v) => v,
        DecodingResult::U8(v) => v.into_iter().map(u16::from).collect(),
        _ => anyhow::bail!("UNSUPPORTED_RASTER"),
    };
    ensure!(
        pixels.len() == (width * height) as usize && !d.more_images(),
        "EXPECTED_SINGLE_BAND"
    );
    Ok(Raster {
        spec,
        sha256: digest(data),
        bbox,
        width,
        height,
        nodata,
        pixels,
    })
}
fn rows<T: serde::de::DeserializeOwned>(
    input: impl Read,
    map: &BTreeMap<String, String>,
    name: &str,
    mut apply: impl FnMut(usize, T) -> Result<()>,
) -> Result<()> {
    let mut reader = csv::Reader::from_reader(input);
    let h = reader
        .headers()?
        .iter()
        .map(|k| map.get(k).map(String::as_str).unwrap_or(k))
        .collect::<csv::StringRecord>();
    reader.set_headers(h);
    for (i, r) in reader.deserialize::<T>().enumerate() {
        r.map_err(anyhow::Error::from)
            .and_then(|x| apply(i + 1, x))
            .with_context(|| format!("{name} row {}", i + 1))?
    }
    Ok(())
}
const FILE_LIMIT: u64 = 64 * 1024 * 1024;
fn budget(name: &str, max: u64) -> Result<u64> {
    match std::env::var(name) {
        Ok(s) => s
            .parse::<u64>()
            .ok()
            .filter(|n| *n > 0 && *n <= max)
            .context("INVALID_BUDGET"),
        Err(std::env::VarError::NotPresent) => Ok(max),
        _ => anyhow::bail!("INVALID_BUDGET"),
    }
}
fn preflight(dir: &Path) -> Result<()> {
    let limit = budget("EONLOCI_INPUT_BYTES", 128 * 1024 * 1024)?;
    let mut total = 0;
    for file in [
        "manifest.json",
        "stations.csv",
        "observations.csv",
        "regions.geojson",
        "mapping.json",
        "grid.tif",
    ] {
        let path = dir.join(file);
        if !path.try_exists()? {
            continue;
        }
        let n = path.metadata()?.len();
        ensure!(n <= FILE_LIMIT, "INPUT_TOO_LARGE {file} {FILE_LIMIT}");
        total += n;
        ensure!(total <= limit, "INPUT_BUDGET {file} {limit}");
    }
    Ok(())
}
pub fn batch(dir: &Path) -> Result<Snapshot> {
    let (mut s, runs) = prepare(dir)?;
    runs.finish(|r| {
        s.observations.push(r);
        Ok(())
    })?;
    s.observations.sort_unstable_by_key(|r| r.source_row);
    Ok(s)
}
pub fn prepare(dir: &Path) -> Result<(Snapshot, Runs)> {
    preflight(dir)?;
    let memory = budget("EONLOCI_IMPORT_BYTES", 2 * 1024 * 1024 * 1024)?;
    let mut inputs = BTreeMap::new();
    let mut input = Input {
        file: File::open(dir.join("observations.csv")).context("observations.csv")?,
        hash: Sha256::new(),
        bytes: 0,
    };
    for name in [
        "manifest.json",
        "stations.csv",
        "observations.csv",
        "regions.geojson",
    ] {
        if name == "observations.csv" {
            continue;
        }
        inputs.insert(name, load(&dir.join(name)).context(name)?);
    }
    let manifest: Manifest = serde_json::from_slice(&inputs["manifest.json"])?;
    ensure!(manifest.srid == 4326, "UNSUPPORTED_SRID");
    for id in [
        &manifest.dataset_id,
        &manifest.version_id,
        &manifest.batch_id,
    ] {
        ensure!(
            !id.is_empty()
                && id.len() <= 128
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)),
            "BAD_ID"
        )
    }
    let map = if dir.join("mapping.json").try_exists()? {
        inputs.insert("mapping.json", load(&dir.join("mapping.json"))?);
        serde_json::from_slice(&inputs["mapping.json"])?
    } else {
        BTreeMap::new()
    };
    let mut stations = BTreeMap::new();
    rows(
        inputs["stations.csv"].as_slice(),
        &map,
        "stations.csv",
        |_, s: Station| {
            let p = [s.lon, s.lat];
            check_point(p)?;
            ensure!(
                !s.station_id.is_empty() && stations.insert(s.station_id, p).is_none(),
                "DUPLICATE_STATION"
            );
            Ok(())
        },
    )?;
    let mut ids = HashSet::new();
    let mut sources = HashSet::new();
    let mut observations = Runs::new()?;
    // Estimate retained inputs, decoded strings, duplicate checks, sort and page staging.
    let base =
        inputs.values().map(|b| b.len() as u64).sum::<u64>() * 5 + stations.len() as u64 * 192;
    ensure!(base <= memory, "IMPORT_BUDGET metadata {memory}");
    rows(
        &mut input,
        &map,
        "observations.csv",
        |source_row, r: Observation| {
            ensure!(
                !r.source_id.is_empty()
                    && !r.observation_id.is_empty()
                    && ids.insert(r.observation_id.clone())
                    && sources.insert(r.source_id.clone()),
                "DUPLICATE_ID"
            );
            let &point = stations.get(&r.station_id).context("UNKNOWN_STATION")?;
            ensure!(
                r.period_seconds == 3600 && r.unit == "mm",
                "BAD_PERIOD_OR_UNIT"
            );
            ensure!(
                r.observed_at.timestamp_subsec_nanos() == 0
                    && r.observed_at.timestamp() <= Time::MAX_UTC.timestamp() - 3600,
                "BAD_TIME"
            );
            let rain_milli = r.rain_mm.as_deref().map(mm).transpose()?;
            ensure!(
                r.quality
                    == if rain_milli.is_some() {
                        "valid"
                    } else {
                        "missing"
                    },
                "QUALITY_MISMATCH"
            );
            ensure!(
                base + (observations.count as u64 + 1) * 768 <= memory,
                "IMPORT_BUDGET observations {memory}"
            );
            observations.push(ReadingV1 {
                observation_id: r.observation_id,
                station_id: r.station_id,
                observed_at: r.observed_at,
                rain_milli,
                source_row,
                source_id: r.source_id,
                point,
            })?;
            Ok(())
        },
    )?;
    let doc: serde_json::Value = serde_json::from_slice(&inputs["regions.geojson"])?;
    ensure!(
        doc["type"] == "FeatureCollection" && doc.get("crs").is_none(),
        "INVALID_COLLECTION"
    );
    let mut regions = Vec::<Region>::new();
    let mut lines = vec![];
    for feature in doc["features"].as_array().context("FEATURES_REQUIRED")? {
        let g = &feature["geometry"];
        let coords = g["coordinates"].clone();
        let geometry: Shape = match g["type"].as_str() {
            Some("LineString") => {
                let points: Vec<Point> = serde_json::from_value(coords)?;
                ensure!(points.len() >= 2, "INVALID_LINE");
                for &p in &points {
                    check_point(p)?
                }
                lines.push(points);
                continue;
            }
            Some("Point") => {
                let point = serde_json::from_value(coords)?;
                check_point(point)?;
                let id = feature["properties"]["station_id"]
                    .as_str()
                    .context("STATION_ID")?;
                ensure!(stations.get(id) == Some(&point), "POINT_MISMATCH");
                continue;
            }
            Some("Polygon") => vec![serde_json::from_value(coords)?],
            Some("MultiPolygon") => serde_json::from_value(coords)?,
            _ => anyhow::bail!("UNSUPPORTED_GEOMETRY"),
        };
        eonloci_core::polygon(&geometry)?;
        let r: Revision = serde_json::from_value(feature["properties"].clone())?;
        ensure!(
            !r.region_id.is_empty()
                && !r.revision.is_empty()
                && r.valid_until.is_none_or(|v| v > r.valid_from),
            "INVALID_REVISION"
        );
        for v in &regions {
            if v.region_id == r.region_id {
                ensure!(
                    r.revision != v.revision
                        && (r.valid_until.is_some_and(|e| e <= v.valid_from)
                            || v.valid_until.is_some_and(|e| e <= r.valid_from)),
                    "OVERLAPPING_REVISION"
                )
            }
        }
        regions.push(Region {
            region_id: r.region_id,
            revision: r.revision,
            valid_from: r.valid_from,
            valid_until: r.valid_until,
            geometry,
        });
    }
    let raster = if let Some(spec) = manifest.asset.clone() {
        let bytes = load(&dir.join("grid.tif")).context("MISSING_ASSET")?;
        ensure!(
            base + observations.count as u64 * 768 + bytes.len() as u64 + 32 * 1024 * 1024
                <= memory,
            "IMPORT_BUDGET raster {memory}"
        );
        let img = raster(&bytes, spec)?;
        inputs.insert("grid.tif", bytes);
        Some(img)
    } else {
        None
    };
    let mut hashes = inputs
        .iter()
        .map(|(&k, b)| (k, digest(b)))
        .collect::<BTreeMap<_, _>>();
    hashes.insert("observations.csv", format!("{:x}", input.hash.finalize()));
    let source_digest = hash(&hashes.into_iter().collect::<Vec<_>>())?;
    Ok((
        Snapshot {
            manifest,
            source_digest,
            stations,
            regions,
            lines,
            observations: vec![],
            raster,
        },
        observations,
    ))
}
pub fn csv_page(page: &Page) -> Result<Vec<u8>> {
    let mut w = csv::Writer::from_writer(vec![]);
    w.write_record([
        "dataset_id",
        "version_id",
        "station_id",
        "observation_id",
        "observed_at",
        "rain_mm",
        "source_id",
        "source_row",
    ])?;
    for r in &page.rows {
        w.serialize((
            &page.dataset_id,
            &page.version_id,
            &r.station_id,
            &r.observation_id,
            r.observed_at,
            r.rain_mm,
            &r.source_id,
            r.source_row,
        ))?
    }
    Ok(w.into_inner()?)
}
