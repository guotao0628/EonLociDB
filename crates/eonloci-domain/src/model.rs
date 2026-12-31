use anyhow::{Result, ensure};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
pub type Time = DateTime<Utc>;
pub type Point = [f64; 2];
pub type Bounds = [f64; 4];
pub type Shape = Vec<Vec<Vec<Point>>>;
pub fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
pub fn hash<T: Serialize>(v: &T) -> Result<String> {
    Ok(digest(&serde_json::to_vec(v)?))
}
pub fn check_point([x, y]: Point) -> Result<()> {
    ensure!(
        (-180.0..=180.).contains(&x) && (-90.0..=90.).contains(&y),
        "INVALID_COORDINATE"
    );
    Ok(())
}
pub fn bounds([w, s, e, n]: Bounds) -> Result<()> {
    check_point([w, s])?;
    check_point([e, n])?;
    ensure!(w < e && s < n, "INVALID_BBOX");
    Ok(())
}
pub fn contains([w, s, e, n]: Bounds, [x, y]: Point) -> bool {
    x >= w && x <= e && y >= s && y <= n
}
pub fn mm(s: &str) -> Result<i64> {
    let (a, b) = s.split_once('.').unwrap_or((s, ""));
    ensure!(
        !a.is_empty()
            && b.len() <= 3
            && a.bytes().chain(b.bytes()).all(|c| c.is_ascii_digit())
            && !s.ends_with('.'),
        "INVALID_RAIN"
    );
    let n = format!("{a}{b:0<3}").parse::<i64>()?;
    ensure!(n <= 1_000_000_000, "RAIN_RANGE");
    Ok(n)
}
macro_rules! record {
($name:ident {$($k:ident:$ty:ty),* $(,)?})=>{
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
pub struct $name {$(pub $k:$ty),*}
}}
record!(Window {
    from: Time,
    until: Time
});
impl Window {
    pub fn validate(&self) -> Result<()> {
        let seconds = (self.until - self.from).num_seconds();
        ensure!(
            (3600..=366 * 86400).contains(&seconds)
                && seconds % 3600 == 0
                && self.from.timestamp_subsec_nanos() == 0
                && self.until.timestamp_subsec_nanos() == 0,
            "INVALID_INTERVAL"
        );
        Ok(())
    }
}
record!(Area{srid:u32,bbox:Option<Bounds>,region_id:Option<String>});
record!(Filter {
    field: String,
    op: String,
    value: serde_json::Number
});
record!(QueryV1{schema:String,dataset_id:String,version_id:Option<String>,area:Area,time:Window,period_seconds:u32,filter:Filter,limit:usize});
impl QueryV1 {
    pub fn validate(&self) -> Result<i64> {
        ensure!(
            self.schema == "eonloci.query.v1"
                && self.period_seconds == 3600
                && self.filter.field == "rain_mm"
                && self.filter.op == "gt",
            "INVALID_QUERY"
        );
        ensure!(
            self.area.srid == 4326 && self.area.bbox.is_some() != self.area.region_id.is_some(),
            "INVALID_AREA"
        );
        if let Some(b) = self.area.bbox {
            bounds(b)?
        }
        ensure!((1..=1000).contains(&self.limit), "LIMIT_EXCEEDED");
        self.time.validate()?;
        mm(&self.filter.value.to_string())
    }
}
record!(AssetSpec {
    asset_id: String,
    time: Window,
    unit: String,
    license: String
});
record!(Manifest{dataset_id:String,version_id:String,parent:Option<String>,batch_id:String,srid:u32,asset:Option<AssetSpec>});
record!(Raster{spec:AssetSpec,sha256:String,bbox:Bounds,width:u32,height:u32,nodata:u16,pixels:Vec<u16>});
record!(Region{region_id:String,revision:String,valid_from:Time,valid_until:Option<Time>,geometry:Shape});
record!(ReadingV1{observation_id:String,station_id:String,observed_at:Time,rain_milli:Option<i64>,source_row:usize,source_id:String,point:Point});
record!(Snapshot{manifest:Manifest,source_digest:String,stations:std::collections::BTreeMap<String,Point>,regions:Vec<Region>,lines:Vec<Vec<Point>>,observations:Vec<ReadingV1>,raster:Option<Raster>});
record!(Row{station_id:String,observation_id:String,observed_at:Time,period_end:Time,rain_mm:f64,source_id:String,source_row:usize,point:Point,region_revision:Option<String>});
record!(Page{schema:String,dataset_id:String,version_id:String,units:String,rows:Vec<Row>,missing_in_scope:usize,truncated:bool,warnings:Vec<String>,mode:String});
impl Raster {
    pub fn sample(&self, [x, y]: Point) -> Result<Option<u16>> {
        bounds(self.bbox)?;
        ensure!(
            self.width > 0
                && self.height > 0
                && (self.width as usize).checked_mul(self.height as usize)
                    == Some(self.pixels.len()),
            "BAD_RASTER_DIMENSIONS"
        );
        let [w, s, e, n] = self.bbox;
        ensure!(x >= w && x < e && y > s && y <= n, "OUTSIDE_RASTER");
        let c = (((x - w) / (e - w) * self.width as f64) as usize).min(self.width as usize - 1);
        let r = (((n - y) / (n - s) * self.height as f64) as usize).min(self.height as usize - 1);
        let v = self.pixels[r * self.width as usize + c];
        Ok((v != self.nodata).then_some(v))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contract() {
        let q: QueryV1 =
            serde_json::from_str(include_str!("../../../fixtures/rain/query.json")).unwrap();
        assert_eq!(q.validate().unwrap(), 30000);
        assert_eq!(q.time.from, "2026-01-01T08:00:00Z".parse::<Time>().unwrap());
        assert!("2026-01-01T08:00:00".parse::<Time>().is_err());
        assert_eq!(
            q,
            serde_json::from_str(&serde_json::to_string(&q).unwrap()).unwrap()
        );
        let mut b = q.clone();
        b.filter.op = "ne".into();
        assert!(b.validate().is_err());
        b = q.clone();
        b.time.until += chrono::Duration::days(400);
        assert!(b.validate().is_err());
        b = q;
        b.time.until -= chrono::Duration::seconds(1);
        assert!(b.validate().is_err());
        assert!(mm("-3").is_err());
        assert_eq!(mm("0.013").unwrap(), 13);
    }
}
