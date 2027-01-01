//! Offline, fixed-resolution EPSG:4326 thematic preview.
use anyhow::{Context, Result, ensure};
use eonloci_domain::model::*;
use serde_json::{Value, json};
const N: usize = 512;
pub fn geojson(page: &Page) -> Value {
    let features:Vec<_>=page.rows.iter().map(|r|json!({"type":"Feature","id":r.observation_id,"geometry":{"type":"Point","coordinates":r.point},"properties":r})).collect();
    json!({"type":"FeatureCollection","version_id":page.version_id,"features":features,"truncated":page.truncated})
}
pub fn render(s: &Snapshot, page: &Page, q: &QueryV1) -> Result<Vec<u8>> {
    let raster = s.raster.as_ref().context("MISSING_ASSET")?;
    ensure!(raster.spec.time == q.time, "MISSING_FRAME");
    ensure!(!page.truncated, "INCOMPLETE_MAP");
    render_page(s, page, q)
}

/// Draw only the supplied page. Use a vector preview when the raster time does not match.
pub fn render_page(s: &Snapshot, page: &Page, q: &QueryV1) -> Result<Vec<u8>> {
    ensure!(
        page.version_id == s.manifest.version_id && page.dataset_id == s.manifest.dataset_id,
        "INCOMPLETE_MAP"
    );
    let raster = s.raster.as_ref().filter(|r| r.spec.time == q.time);
    let [w, south, e, n] = q
        .area
        .bbox
        .or_else(|| s.raster.as_ref().map(|r| r.bbox))
        .unwrap_or([-180., -90., 180., 90.]);
    let (dx, dy) = (e - w, n - south);
    let world = |x: usize, y: usize| {
        [
            w + dx * (x as f64 - 16.) / 480.,
            n - dy * (y as f64 - 16.) / 480.,
        ]
    };
    let mut img = vec![0; N * N * 4];
    for (i, c) in img.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        if let Some(raster) = raster
            && let Ok(Some(v)) = raster.sample(world(i % N, i / N))
        {
            c.copy_from_slice(&match v {
                0 => [227, 244, 243, 255],
                1..=30 => [130, 206, 203, 255],
                31..=35 => [55, 162, 180, 255],
                _ => [30, 105, 155, 255],
            })
        }
    }
    let pixel = |[x, y]: Point| {
        [
            ((x - w) / dx * 480. + 16.).round() as i32,
            ((n - y) / dy * 480. + 16.).round() as i32,
        ]
    };
    let mut paint = |[x, y]: [i32; 2], radius: i32, color: [u8; 4]| {
        if !(-12..524).contains(&x) || !(-12..524).contains(&y) {
            return;
        }
        for j in -radius..=radius {
            for k in -radius..=radius {
                if k * k + j * j <= radius * radius
                    && (0..512).contains(&(x + k))
                    && (0..512).contains(&(y + j))
                {
                    let a = ((y + j) as usize * N + (x + k) as usize) * 4;
                    img[a..a + 4].copy_from_slice(&color)
                }
            }
        }
    };
    let mut line = |path: &[Point], color| {
        for edge in path.windows(2) {
            let [a, b] = pixel(edge[0]);
            let [c, d] = pixel(edge[1]);
            let steps = (a.abs_diff(c).max(b.abs_diff(d))).clamp(1, 2048);
            for k in 0..=steps {
                let f = k as f64 / steps as f64;
                paint(
                    [
                        (a as f64 * (1. - f) + c as f64 * f) as i32,
                        (b as f64 * (1. - f) + d as f64 * f) as i32,
                    ],
                    1,
                    color,
                )
            }
        }
    };
    for r in &s.regions {
        if q.area
            .region_id
            .as_ref()
            .is_none_or(|id| id == &r.region_id)
            && r.valid_from <= q.time.from
            && r.valid_until.is_none_or(|t| t > q.time.from)
        {
            for ring in r.geometry.iter().flatten() {
                line(ring, [18, 52, 66, 255])
            }
        }
    }
    for path in &s.lines {
        line(path, [20, 81, 207, 255])
    }
    for row in &page.rows {
        paint(pixel(row.point), 9, [255, 255, 255, 255]);
        paint(pixel(row.point), 6, [232, 76, 29, 255]);
    }
    let mut out = vec![];
    {
        let mut encoder = png::Encoder::new(&mut out, N as u32, N as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&img)?;
        writer.finish()?;
    }
    Ok(out)
}
