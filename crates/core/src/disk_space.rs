use std::path::{Path, PathBuf};

use sysinfo::Disks;

use crate::error::{Error, Result};
use crate::registry::Estimate;

/// Free bytes on the drive that holds `dir`, which need not exist yet; `None` if no
/// drive is found.
pub fn free_bytes(dir: &Path) -> Option<u64> {
    // Canonical Windows paths carry a verbatim prefix (\\?\C:\) that mount points lack.
    let dir = match dir.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(drive_path) if drive_path.as_bytes().get(1) == Some(&b':') => {
            PathBuf::from(drive_path)
        }
        _ => std::path::absolute(dir).ok()?,
    };
    let disks = Disks::new_with_refreshed_list().ok()?;
    // A drive mounted into a folder of another one has the longer mount point.
    disks
        .iter()
        .filter(|disk| dir.starts_with(disk.mount_point()))
        .max_by_key(|disk| disk.mount_point().as_os_str().len())
        .map(|disk| disk.available_space())
}

/// Fails with [`Error::InsufficientDiskSpace`] if `needed` is known and above `free`;
/// an unknown size or free space never blocks.
pub fn check_disk_space(needed: Estimate<u64>, free: Option<u64>) -> Result<()> {
    match (needed, free) {
        (Estimate::Known(needed), Some(free)) if needed > free => {
            Err(Error::InsufficientDiskSpace { needed, free })
        }
        _ => Ok(()),
    }
}
