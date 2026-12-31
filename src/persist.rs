// SPDX-License-Identifier: GPL-3.0-or-later

//! Private sibling files for atomically publishing small user-owned settings.

use anyhow::{Context, Result, ensure};
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

pub(crate) fn json(path: &Path, value: &impl serde::Serialize) -> Result<()> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    write(path, &bytes)
}

/// A destination is either missing or a regular, unlinked file. Cap the read
/// so a corrupt file cannot trigger an unbounded allocation or block on a FIFO.
pub(crate) fn existing(path: &Path, limit: usize) -> Result<Option<Vec<u8>>> {
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let meta = file.metadata()?;
    // A competing atomic rename may have unlinked our open descriptor.
    ensure!(
        meta.is_file() && meta.nlink() <= 1,
        "invalid settings target"
    );
    let mut data = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut data)?;
    Ok(Some(data))
}

pub(crate) fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().context("missing settings directory")?;
    DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    if existing(path, bytes.len())?.as_deref() == Some(bytes)
        && fs::symlink_metadata(path)?.permissions().mode() & 0o777 == 0o600
    {
        return Ok(());
    }

    let mut tmp = tempfile::Builder::new()
        .prefix(".arcvoice-")
        .tempfile_in(dir)?;
    tmp.as_file()
        .set_permissions(fs::Permissions::from_mode(0o600))?;
    tmp.write_all(bytes).context("write staged settings")?;
    tmp.persist(path)
        .map_err(|error| error.error)
        .context("publish settings")?;
    Ok(())
}
