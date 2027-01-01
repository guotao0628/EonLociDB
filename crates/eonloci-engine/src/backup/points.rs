//! Immutable, content-addressed checkpoint sets. A point is visible only after all files sync.
use super::*;
use std::time::{SystemTime, UNIX_EPOCH};
fn digest(path: &Path) -> Result<(u64, String)> {
    let mut h = Sha256::new();
    let n = std::io::copy(&mut File::open(path)?, &mut h)?;
    Ok((n, format!("{:x}", h.finalize())))
}
fn save(dir: &Path, mut reader: impl std::io::Read, expected: &(u64, String)) -> Result<bool> {
    let dest = dir.join(&expected.1);
    if dest.try_exists()? {
        ensure!(digest(&dest)? == *expected, "CORRUPT_OBJECT");
        return Ok(false);
    }
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    std::io::copy(&mut reader, &mut tmp)?;
    tmp.as_file().sync_all()?;
    ensure!(digest(tmp.path())? == *expected, "COPY_MISMATCH");
    tmp.persist_noclobber(dest)?;
    Ok(true)
}
impl Store {
    pub fn save_point(&self, dir: &Path) -> Result<(String, usize, u64)> {
        ensure!(
            !self.poison && self.role == Role::Admin && !self.degraded && !self.check_manifest()?,
            "ACCESS_DENIED"
        );
        fs::create_dir_all(dir)?;
        ensure!(
            !dir.canonicalize()?.starts_with(self.root.canonicalize()?),
            "BACKUP_INSIDE_DATABASE"
        );
        let _guard = Self::lock(dir)?;
        let id = dir.join("owner");
        if !id.try_exists()? {
            write_sync(&id, &self.id)?;
        }
        ensure!(read(&id)? == self.id, "DATABASE_MISMATCH");
        let m = Manifest {
            format: 1,
            database: self.id,
            generation: self.generation,
            files: check_files(&self.root, Some(self.id))?,
        };
        ensure!(m.files["wal"].0 == 0, "BACKUP_WAL_NOT_EMPTY");
        let mut count = 0;
        let mut bytes = 0;
        for (name, item) in &m.files {
            if save(dir, File::open(self.root.join(name))?, item)? {
                count += 1;
                bytes += item.0
            }
        }
        sync_dir(dir)?;
        let body = serde_json::to_vec(&m)?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let point = format!("{now:020}-{:x}.point", Sha256::digest(&body));
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        std::io::Write::write_all(&mut temp, &body)?;
        temp.as_file().sync_all()?;
        temp.persist_noclobber(dir.join(&point))?;
        sync_dir(dir)?;
        Ok((point, count, bytes))
    }
    pub fn recover_point(dir: &Path, dest: &Path, at: u128) -> Result<String> {
        let mut points = Vec::new();
        for item in fs::read_dir(dir)? {
            let name = item?.file_name().to_string_lossy().into_owned();
            if name.ends_with(".point") {
                let (stamp, _) = name.split_once('-').context("BAD_POINT")?;
                ensure!(
                    stamp.len() == 20 && stamp.bytes().all(|b| b.is_ascii_digit()),
                    "BAD_POINT"
                );
                if stamp.parse::<u128>()? <= at {
                    points.push(name);
                }
            }
        }
        let point = points.into_iter().max().context("NO_CHECKPOINT")?;
        let data = read(&dir.join(&point))?;
        ensure!(
            point[21..] == format!("{:x}.point", Sha256::digest(&data)),
            "BAD_POINT"
        );
        let m: Manifest = serde_json::from_slice(&data)?;
        ensure!(
            m.format == 1 && read(&dir.join("owner"))? == m.database,
            "DATABASE_MISMATCH"
        );
        let stage = tempfile::tempdir_in(
            dest.parent()
                .filter(|x| !x.as_os_str().is_empty())
                .unwrap_or(Path::new(".")),
        )?;
        for (name, (_, hash)) in &m.files {
            ensure!(
                hash.len() == 64
                    && hash.bytes().all(|b| b.is_ascii_hexdigit())
                    && (CORE.contains(&name.as_str())
                        || name == "series.head"
                        || [".receipt", ".eon3"]
                            .iter()
                            .any(|s| name.strip_suffix(s).is_some_and(
                                |k| !k.is_empty() && k.bytes().all(|b| b.is_ascii_hexdigit())
                            ))),
                "BAD_POINT"
            );
            let path = dir.join(hash);
            ensure!(path.symlink_metadata()?.is_file(), "BAD_OBJECT");
            ensure!(digest(&path)? == m.files[name], "CHECKPOINT_MISMATCH");
            fs::copy(path, stage.path().join(name))?;
        }
        ensure!(inventory(stage.path())? == m.files, "CHECKPOINT_MISMATCH");
        transfer(stage.path(), dest, &m, false)?;
        Ok(point)
    }
}
