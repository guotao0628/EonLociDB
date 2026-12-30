use super::*;

pub(super) fn encoded_size(rows: &Records) -> Result<usize> {
    let mut pages = 1;
    let mut used = 48;
    let mut obs = false;
    for (k, v) in rows {
        let bytes = 6 + k.len() + v.len();
        ensure!(bytes <= END - 48, "ROW_TOO_LARGE");
        let next = k.starts_with("obs/");
        if used + bytes > END || (used > 48 && next != obs) {
            pages += 1;
            used = 48;
        }
        obs = next;
        used += bytes;
    }
    let limit = match std::env::var("EONLOCI_WRITE_BYTES") {
        Ok(s) => s
            .parse::<usize>()
            .ok()
            .filter(|n| (PAGE..=MAX).contains(n))
            .context("INVALID_BUDGET")?,
        Err(std::env::VarError::NotPresent) => MAX,
        _ => anyhow::bail!("INVALID_BUDGET"),
    };
    check(pages * PAGE, limit)
}

fn check(size: usize, limit: usize) -> Result<usize> {
    ensure!(size <= limit, "WRITE_SET_FULL encode {size} limit {limit}");
    Ok(size)
}

pub(super) fn disk(path: &Path, required: u64) -> Result<()> {
    let available = free(path)?;
    ensure!(
        available >= required,
        "DISK_BUDGET required {required} available {available}"
    );
    Ok(())
}

#[cfg(windows)]
fn free(path: &Path) -> Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    let path: Vec<_> = path
        .canonicalize()?
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect();
    let mut n = 0;
    // SAFETY: terminated wide path and live output storage, other outputs are optional.
    if unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            path.as_ptr(),
            &mut n,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(n)
}
#[cfg(unix)]
fn free(path: &Path) -> Result<u64> {
    use std::os::unix::ffi::OsStrExt;
    let name = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    let mut data = std::mem::MaybeUninit::uninit();
    // SAFETY: the path lives across the call, statvfs fills the struct on success.
    if unsafe { libc::statvfs(name.as_ptr(), data.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    // SAFETY: statvfs succeeded.
    let stat = unsafe { data.assume_init() };
    Ok((stat.f_bavail as u128 * stat.f_frsize as u128).min(u64::MAX as u128) as u64)
}

#[test]
fn transaction_limits() {
    assert!(check(MAX - PAGE, MAX).is_ok());
    assert!(check(MAX, MAX).is_ok());
    assert!(check(MAX + PAGE, MAX).is_err());
}
