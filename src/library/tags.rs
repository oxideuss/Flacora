//! Atomic FLAC metadata writes with unchanged audio frames.
use crate::runner::JobHandle;
use metaflac::Tag;
use std::{
    fs::{self, File},
    io::{self, BufReader, BufWriter},
    path::Path,
};
pub fn update_tag(
    file: &Path,
    cancel: Option<&JobHandle>,
    apply: impl FnOnce(&mut Tag) -> io::Result<bool>,
) -> io::Result<bool> {
    if !file
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("flac"))
        || !file.symlink_metadata()?.is_file()
    {
        return Err(io::Error::other("Select a regular FLAC file"));
    }
    let original = File::open(file)?;
    let before = original.metadata()?;
    let mut reader = BufReader::new(original);
    let mut tag =
        Tag::read_from(&mut reader).map_err(|_| io::Error::other("Invalid FLAC metadata"))?;
    if tag.get_streaminfo().is_none() {
        return Err(io::Error::other("Missing FLAC stream information"));
    }
    if !apply(&mut tag)? {
        return Ok(false);
    }
    if before.permissions().readonly() {
        return Err(io::Error::other("The FLAC file is read-only"));
    }
    let folder = file
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let temp = tempfile::Builder::new()
        .prefix(".flacora-tags-")
        .tempfile_in(folder)?;
    let mut writer = BufWriter::new(temp);
    tag.write_to(&mut writer)
        .map_err(|_| io::Error::other("Could not write FLAC metadata"))?;
    if io::copy(&mut reader, &mut writer)? == 0 {
        return Err(io::Error::other("Missing FLAC audio"));
    }
    let temp = writer.into_inner().map_err(|err| err.into_error())?;
    drop(reader);
    temp.as_file().set_permissions(before.permissions())?;
    temp.as_file().sync_all()?;
    let after = fs::symlink_metadata(file)?;
    if !after.is_file() || (before.len(), before.modified()?) != (after.len(), after.modified()?) {
        return Err(io::Error::other("The FLAC changed while updating tags"));
    }
    if cancel.is_some_and(JobHandle::is_cancelled) {
        return Err(io::Error::other("Cancelled"));
    }
    temp.persist(file)?;
    Ok(true)
}
