//! Immutable bulk-loaded trees. Internal fences are inclusive upper keys.
use super::*;
const FAN: usize = 64;
type Key = (Time, usize);
#[derive(Serialize, Deserialize)]
enum Node {
    Leaf(usize),
    Branch(Vec<(Key, Node)>),
}
impl Node {
    fn find(&self, key: Key) -> Option<usize> {
        match self {
            Self::Leaf(i) => Some(*i),
            Self::Branch(b) => b.get(b.partition_point(|x| x.0 < key))?.1.find(key),
        }
    }
}
#[derive(Serialize, Deserialize)]
struct Spatial {
    bbox: Bounds,
    ids: Vec<usize>,
    children: Vec<Spatial>,
}
impl Spatial {
    fn build(ids: &mut [usize], data: &[ReadingV1], axis: usize) -> Self {
        let mut bbox = [180., 90., -180., -90.];
        for &id in ids.iter() {
            let p = data[id].point;
            for d in 0..2 {
                bbox[d] = f64::min(bbox[d], p[d]);
                bbox[d + 2] = f64::max(bbox[d + 2], p[d]);
            }
        }
        if ids.len() <= FAN {
            return Self {
                bbox,
                ids: ids.to_vec(),
                children: vec![],
            };
        }
        ids.sort_unstable_by(|&a, &b| data[a].point[axis].total_cmp(&data[b].point[axis]));
        let size = ids.len().div_ceil(FAN).max(FAN);
        Self {
            bbox,
            ids: vec![],
            children: ids
                .chunks_mut(size)
                .map(|s| Self::build(s, data, 1 - axis))
                .collect(),
        }
    }
    fn search(&self, b: Bounds, out: &mut Vec<usize>) {
        let a = self.bbox;
        if a[0] > b[2] || a[1] > b[3] || a[2] < b[0] || a[3] < b[1] {
            return;
        }
        out.extend(&self.ids);
        for child in &self.children {
            child.search(b, out)
        }
    }
}
#[derive(Serialize, Deserialize)]
pub struct Indexes {
    generation: String,
    root: Node,
    leaves: Vec<Vec<Key>>,
    spatial: Spatial,
}
impl Indexes {
    pub fn build(s: &Snapshot) -> Self {
        let mut keys = s
            .observations
            .iter()
            .enumerate()
            .map(|(i, r)| (r.observed_at, i))
            .collect::<Vec<_>>();
        keys.sort_unstable();
        let leaves = keys.chunks(FAN).map(|x| x.to_vec()).collect::<Vec<_>>();
        let mut nodes = leaves
            .iter()
            .enumerate()
            .map(|(i, b)| (*b.last().unwrap(), Node::Leaf(i)))
            .collect::<Vec<_>>();
        while nodes.len() > FAN {
            let mut next = vec![];
            let mut iter = nodes.into_iter();
            loop {
                let b = iter.by_ref().take(FAN).collect::<Vec<_>>();
                if b.is_empty() {
                    break;
                }
                next.push((b.last().unwrap().0, Node::Branch(b)))
            }
            nodes = next
        }
        let spatial = Spatial::build(&mut (0..keys.len()).collect::<Vec<_>>(), &s.observations, 0);
        Self {
            generation: s.source_digest.clone(),
            root: Node::Branch(nodes),
            leaves,
            spatial,
        }
    }
    pub fn valid_for(&self, s: &Snapshot) -> bool {
        self.generation == s.source_digest
    }
    pub fn candidates(&self, q: &QueryV1, plan: Plan) -> Vec<usize> {
        let mut ids = vec![];
        if matches!(plan, Plan::Both | Plan::Space) {
            self.spatial
                .search(q.area.bbox.unwrap_or([-180., -90., 180., 90.]), &mut ids);
            ids.sort_unstable();
            ids.dedup();
            if matches!(plan, Plan::Space) {
                return ids;
            }
        }
        let Some(i) = self.root.find((q.time.from, 0)) else {
            return vec![];
        };
        self.leaves[i..]
            .iter()
            .flatten()
            .skip_while(|k| k.0 < q.time.from)
            .take_while(|k| k.0 < q.time.until)
            .filter_map(|&(_, id)| {
                (!matches!(plan, Plan::Both) || ids.binary_search(&id).is_ok()).then_some(id)
            })
            .collect()
    }
}
