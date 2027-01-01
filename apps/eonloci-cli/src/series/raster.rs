use super::*;
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Grid {
    pub at: String,
    pub source: String,
    pub crs: String,
    pub area: [f64; 4],
    pub width: usize,
    pub height: usize,
    pub categorical: bool,
    pub unit: String,
    pub cells: Vec<Option<f64>>,
}
impl Grid {
    fn validate(&self) -> Result<()> {
        time(&self.at)?;
        ensure!(
            self.crs == "EPSG:4326"
                && valid(&self.source)
                && valid(&self.unit)
                && bounds(self.area)
                && self.area[0] < self.area[2]
                && self.area[1] < self.area[3]
                && self.width > 0
                && self.height > 0
                && self.width.checked_mul(self.height) == Some(self.cells.len())
                && self.cells.len() <= 1_000_000
                && self
                    .cells
                    .iter()
                    .flatten()
                    .all(|v| v.is_finite() && (!self.categorical || v.fract() == 0.)),
            "INVALID_GRID"
        );
        Ok(())
    }
    fn sample(&self, x: f64, y: f64) -> Option<f64> {
        let [l, b, r, t] = self.area;
        if x < l || x >= r || y <= b || y > t {
            return None;
        }
        let col = ((x - l) / (r - l) * self.width as f64) as usize;
        let row = ((t - y) / (t - b) * self.height as f64) as usize;
        if col >= self.width || row >= self.height {
            return None;
        }
        self.cells[row * self.width + col]
    }
}
pub(super) fn add_grid(root: &Path, mut h: Head, name: &str, mut g: Grid) -> Result<Value> {
    g.validate()?;
    ensure!(valid(name) && !h.grids.contains_key(name), "GRID_EXISTS");
    let chunks = g
        .cells
        .chunks(4096)
        .map(|v| put(root, &serde_json::to_vec(v)?))
        .collect::<Result<Vec<_>>>()?;
    g.cells.clear();
    let id = put(root, &serde_json::to_vec(&(g, chunks))?)?;
    h.grids.insert(name.to_owned(), id);
    publish(root, h)
}
fn read_grid(root: &Path, h: &Head, name: &str) -> Result<Grid> {
    let (mut g, chunks): (Grid, Vec<String>) =
        serde_json::from_slice(&object(root, h.grids.get(name).context("UNKNOWN_GRID")?)?)?;
    ensure!(chunks.len() <= 245, "INVALID_GRID");
    for id in chunks {
        g.cells
            .extend(serde_json::from_slice::<Vec<Option<f64>>>(&object(
                root, &id,
            )?)?);
    }
    g.validate()?;
    Ok(g)
}
pub(super) fn compare(root: &Path, h: &Head, a: &str, b: &str, tile: usize) -> Result<Value> {
    let first = read_grid(root, h, a)?;
    let last = read_grid(root, h, b)?;
    ensure!(
        first.unit == last.unit
            && first.categorical == last.categorical
            && time(&first.at)? < time(&last.at)?,
        "GRID_MISMATCH"
    );
    let start = tile.checked_mul(4096).context("BAD_TILE")?;
    ensure!(start < first.cells.len(), "BAD_TILE");
    let [l, b, r, t] = first.area;
    let mut values = vec![];
    for i in start..(start + 4096).min(first.cells.len()) {
        let x = l + ((i % first.width) as f64 + 0.5) * (r - l) / first.width as f64;
        let y = t - ((i / first.width) as f64 + 0.5) * (t - b) / first.height as f64;
        values.push(match (first.cells[i], last.sample(x, y)) {
            (Some(a), Some(b)) if first.categorical => json!(a != b),
            (Some(a), Some(b)) => {
                ensure!((b - a).is_finite(), "NUMERIC_OVERFLOW");
                json!(b - a)
            }
            _ => Value::Null,
        });
    }
    Ok(
        json!({"tile":tile,"version":h.version,"crs":first.crs,"area":first.area,"width":first.width,"height":first.height,"sources":[first.source,last.source],"times":[first.at,last.at],"unit":if first.categorical{"changed"}else{&first.unit},"values":values}),
    )
}
