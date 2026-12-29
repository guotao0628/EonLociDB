use eonloci_domain::model::*;
use serde_json::{Value, json};
pub fn describe(s: &Snapshot, area: Option<Bounds>, window: Option<&Window>) -> Value {
    let asset=s.raster.as_ref().filter(|r|{
let a=r.bbox;
area.is_none_or(|b|a[0]<=b[2]&&a[1]<=b[3]&&a[2]>=b[0]&&a[3]>=b[1])&&window.is_none_or(|t|r.spec.time.from<t.until&&r.spec.time.until>t.from)
}).map(|r|json!({"metadata":r.spec,"bbox":r.bbox,"srid":4326,"sha256":r.sha256,"width":r.width,"height":r.height,"band":1,"nodata":r.nodata,"version_id":s.manifest.version_id}));
    json!({"dataset_id":s.manifest.dataset_id,"version_id":s.manifest.version_id,"source_digest":s.source_digest,"srid":4326,"axis":"lon,lat","stations":s.stations.len(),"observations":s.observations.len(),"asset":asset})
}
