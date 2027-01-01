//! Backup images are immutable. Only the validated working copy loses the manifest.
mod points;
use super::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const MANIFEST: &str = "backup.json";
const CORE: [&str; 6] = ["data0", "data1", "meta0", "meta1", "wal", "identity"];

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: u32,
    database: [u8; 16],
    generation: u64,
    files: BTreeMap<String, (u64, String)>,
}

fn inventory(root: &Path) -> Result<BTreeMap<String, (u64, String)>> {
    check_files(root, None)
}
fn check_files(root: &Path, identity: Option<[u8; 16]>) -> Result<BTreeMap<String, (u64, String)>> {
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(root)? {
        let item = entry?;
        let name = item
            .file_name()
            .into_string()
            .map_err(|_| anyhow::anyhow!("BAD_FILENAME"))?;
        if !CORE.contains(&name.as_str())
            && !name.ends_with(".receipt")
            && !name.ends_with(".eon3")
            && name != "series.head"
        {
            continue;
        }
        ensure!(item.file_type()?.is_file(), "BAD_BACKUP_FILE");
        if let Some(id) = identity
            && let Some(key) = name.strip_suffix(".receipt")
        {
            let b = read(&item.path())?;
            ensure!(
                key.len() == 32
                    && key.bytes().all(|c| c.is_ascii_hexdigit())
                    && b.len() >= 20
                    && b[..16] == id
                    && hash(&b[16..b.len() - 4]).to_le_bytes() == b[b.len() - 4..],
                "BAD_RECEIPT"
            );
            files.insert(name, (b.len() as u64, format!("{:x}", Sha256::digest(&b))));
            continue;
        }
        let mut f = File::open(item.path())?;
        let mut h = Sha256::new();
        let n = std::io::copy(&mut f, &mut h)?;
        let digest = format!("{:x}", h.finalize());
        if let Some(key) = name.strip_suffix(".eon3") {
            ensure!(key == digest, "CORRUPT_SEGMENT");
        }
        files.insert(name, (n, digest));
    }
    ensure!(
        CORE.iter().all(|k| files.contains_key(*k)),
        "BACKUP_INCOMPLETE"
    );
    Ok(files)
}

fn validate(root: &Path) -> Result<Manifest> {
    let m: Manifest =
        serde_json::from_slice(&read(&root.join(MANIFEST))?).context("BAD_MANIFEST")?;
    ensure!(
        m.format == 1 && m.files == inventory(root)?,
        "BACKUP_MISMATCH"
    );
    Ok(m)
}

fn transfer(root: &Path, dest: &Path, m: &Manifest, backup: bool) -> Result<()> {
    ensure!(!dest.try_exists()?, "DESTINATION_EXISTS");
    let parent = dest
        .parent()
        .filter(|x| !x.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    budget::disk(
        parent,
        m.files.values().map(|(n, _)| n).sum::<u64>() + PAGE as u64,
    )?;
    let temp = tempfile::Builder::new()
        .prefix(".eon-transfer-")
        .tempdir_in(parent)?;
    for name in m.files.keys() {
        let mut input = File::open(root.join(name))?;
        let mut output = File::create(temp.path().join(name))?;
        std::io::copy(&mut input, &mut output)?;
        output.sync_all()?;
        cut("copy");
    }
    ensure!(
        m.files == check_files(temp.path(), Some(m.database))?,
        "BACKUP_MISMATCH"
    );
    ensure!(m.files["wal"].0 == 0, "BACKUP_WAL_NOT_EMPTY");
    {
        let (mut db, _) = Store::open_mode(temp.path(), Role::Reader, true)?;
        let mut last = None;
        for no in 0..db.total_pages {
            let mut rows = db.page(no)?;
            if let Some((k, _)) = rows.first_key_value() {
                ensure!(
                    last.as_ref().is_none_or(|v: &String| v < k),
                    "BAD_KEY_ORDER"
                );
                last = rows.pop_last().map(|r| r.0);
            }
        }
        ensure!(
            !db.degraded && db.id == m.database && db.generation == m.generation,
            "BACKUP_MISMATCH"
        );
    }
    if backup {
        write_sync(&temp.path().join(MANIFEST), &serde_json::to_vec_pretty(m)?)?;
        ensure!(
            serde_json::from_slice::<Manifest>(&read(&temp.path().join(MANIFEST))?)? == *m,
            "BAD_MANIFEST"
        );
    }
    sync_dir(temp.path())?;
    cut("validated");
    ensure!(!dest.try_exists()?, "DESTINATION_EXISTS");
    fs::rename(temp.path(), dest)?;
    sync_dir(parent)?;
    Ok(())
}

impl Store {
    pub fn receipts(&self, mut visit: impl FnMut(&str, &[u8]) -> Result<()>) -> Result<()> {
        for item in fs::read_dir(&self.root)? {
            if let Some(k) = item?
                .file_name()
                .to_str()
                .and_then(|s| s.strip_suffix(".receipt"))
            {
                visit(k, &self.receipt(k)?)?;
            }
        }
        Ok(())
    }
    pub fn check_manifest(&self) -> Result<bool> {
        if !self.root.join(MANIFEST).try_exists()? {
            return Ok(false);
        }
        let m = validate(&self.root)?;
        ensure!(
            self.generation == m.generation && self.id == m.database,
            "BACKUP_MISMATCH"
        );
        Ok(true)
    }
    pub fn backup(&self, dest: &Path) -> Result<()> {
        ensure!(!self.poison && self.role == Role::Admin, "ACCESS_DENIED");
        ensure!(!self.degraded, "DEGRADED_METADATA");
        self.check_manifest()?;
        let m = Manifest {
            format: 1,
            database: self.id,
            generation: self.generation,
            files: inventory(&self.root)?,
        };
        transfer(&self.root, dest, &m, true)
    }
    pub fn restore(root: &Path, dest: &Path, legacy: bool) -> Result<(u64, bool)> {
        let _guard = Self::lock(root)?;
        let verified = root.join(MANIFEST).try_exists()?;
        let m = if verified {
            validate(root)?
        } else {
            ensure!(legacy, "MANIFEST_REQUIRED");
            let files = inventory(root)?;
            ensure!(files["wal"].0 == 0, "BACKUP_WAL_NOT_EMPTY");
            let id = read(&root.join("identity"))?;
            let meta = read(&root.join("meta0"))?;
            ensure!(valid(&id) && valid(&meta), "BAD_LEGACY_BACKUP");
            Manifest {
                format: 1,
                database: id[8..24].try_into()?,
                generation: number(&meta, 24),
                files,
            }
        };
        transfer(root, dest, &m, false)?;
        Ok((m.generation, verified))
    }
}
