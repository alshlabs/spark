#[cfg(test)]
mod test;

use std::io::Read;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;

const EVENT: &str = "event.json";
const WORKFLOW: &str = "workflow";

/// How much an archive may unpack to.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
  /// Largest total size of the decompressed archive, tar headers included.
  pub max_unpacked_bytes: u64,
  pub max_entries: usize,
}

/// An archive that could not be packed or unpacked.
#[derive(Debug, thiserror::Error)]
pub enum WorkflowArchiveError {
  /// The workflow folder could not be packed.
  #[error("unable to pack {}", .path.display())]
  Pack {
    path: PathBuf,
    #[source]
    source: std::io::Error,
  },
  /// The archive is not a readable tar.gz.
  #[error("unable to read archive")]
  Corrupt(#[source] std::io::Error),
  /// The archive decompresses to more than [`Limits::max_unpacked_bytes`].
  #[error("archive unpacks to more than {0} bytes")]
  TooLarge(u64),
  /// The archive holds more than [`Limits::max_entries`] entries.
  #[error("archive has more than {0} entries")]
  TooManyEntries(usize),
  /// An entry is not a file or directory, or its path is not `event.json` or under `workflow/`.
  #[error("archive entry {} is not allowed", .path.display())]
  UnsafeEntry { path: PathBuf },
  /// The archive has no `event.json`.
  #[error("archive has no event.json")]
  MissingEvent,
  /// The archive has more than one `event.json`.
  #[error("archive has more than one event.json")]
  DuplicateEvent,
  /// `event.json` is not valid JSON.
  #[error("event.json is not valid JSON")]
  InvalidEvent(#[source] serde_json::Error),
  /// A file or directory could not be written while unpacking.
  #[error("unable to write {}", .path.display())]
  Write {
    path: PathBuf,
    #[source]
    source: std::io::Error,
  },
}

/// Packs `event` as `event.json` and the folder `workflow_dir` as `workflow/` into a tar.gz.
/// Symlinks in the folder are packed as the files they point to.
pub fn pack(
  workflow_dir: &Path,
  event: &serde_json::Value,
) -> Result<Vec<u8>, WorkflowArchiveError> {
  let pack_error = |source| WorkflowArchiveError::Pack {
    path: workflow_dir.to_owned(),
    source,
  };
  let event = serde_json::to_vec(event).map_err(|error| pack_error(error.into()))?;
  let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
    Vec::new(),
    flate2::Compression::default(),
  ));
  let mut header = tar::Header::new_gnu();
  header.set_entry_type(tar::EntryType::Regular);
  header.set_size(
    u64::try_from(event.len()).map_err(|error| pack_error(std::io::Error::other(error)))?,
  );
  header.set_mode(0o644);
  builder
    .append_data(&mut header, EVENT, event.as_slice())
    .map_err(pack_error)?;
  builder
    .append_dir_all(WORKFLOW, workflow_dir)
    .map_err(pack_error)?;
  builder
    .into_inner()
    .and_then(flate2::write::GzEncoder::finish)
    .map_err(pack_error)
}

/// Unpacks an archive made by [`pack`]: writes what is under `workflow/` into `dest`, and returns
/// the parsed `event.json`. Only files and directories are accepted, every path must stay inside
/// the archive's layout, and the limits are checked before anything is written.
pub fn unpack(
  archive: &[u8],
  dest: &Path,
  limits: Limits,
) -> Result<serde_json::Value, WorkflowArchiveError> {
  let mut tar = Vec::new();
  flate2::read::GzDecoder::new(archive)
    .take(limits.max_unpacked_bytes.saturating_add(1))
    .read_to_end(&mut tar)
    .map_err(WorkflowArchiveError::Corrupt)?;
  if !matches!(u64::try_from(tar.len()), Ok(len) if len <= limits.max_unpacked_bytes) {
    return Err(WorkflowArchiveError::TooLarge(limits.max_unpacked_bytes));
  }

  let mut entries = Vec::new();
  let mut event = None;
  let mut archive = tar::Archive::new(tar.as_slice());
  for entry in archive.entries().map_err(WorkflowArchiveError::Corrupt)? {
    let mut entry = entry.map_err(WorkflowArchiveError::Corrupt)?;
    if entries.len() >= limits.max_entries {
      return Err(WorkflowArchiveError::TooManyEntries(limits.max_entries));
    }
    let path = entry
      .path()
      .map_err(WorkflowArchiveError::Corrupt)?
      .into_owned();
    let kind = entry.header().entry_type();
    let unsafe_entry = || WorkflowArchiveError::UnsafeEntry { path: path.clone() };
    if !kind.is_file() && !kind.is_dir() {
      return Err(unsafe_entry());
    }
    let mut parts = Vec::new();
    for component in path.components() {
      match component {
        Component::Normal(part) => parts.push(part),
        Component::CurDir => {}
        Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
          return Err(unsafe_entry());
        }
      }
    }
    let Some((first, rest)) = parts.split_first() else {
      continue;
    };
    if *first == EVENT && rest.is_empty() && kind.is_file() {
      if event.is_some() {
        return Err(WorkflowArchiveError::DuplicateEvent);
      }
      event =
        Some(serde_json::from_reader(&mut entry).map_err(WorkflowArchiveError::InvalidEvent)?);
      continue;
    }
    if *first != WORKFLOW || (rest.is_empty() && kind.is_file()) {
      return Err(unsafe_entry());
    }
    let target: PathBuf = rest.iter().collect();
    let mut contents = Vec::new();
    if kind.is_file() {
      entry
        .read_to_end(&mut contents)
        .map_err(WorkflowArchiveError::Corrupt)?;
    }
    entries.push((target, kind.is_dir(), contents));
  }
  let event = event.ok_or(WorkflowArchiveError::MissingEvent)?;

  let write_error = |path: &Path| {
    let path = path.to_owned();
    move |source| WorkflowArchiveError::Write { path, source }
  };
  std::fs::create_dir_all(dest).map_err(write_error(dest))?;
  for (target, is_dir, contents) in entries {
    let path = dest.join(target);
    if is_dir {
      std::fs::create_dir_all(&path).map_err(write_error(&path))?;
      continue;
    }
    if let Some(parent) = path.parent() {
      std::fs::create_dir_all(parent).map_err(write_error(parent))?;
    }
    std::fs::write(&path, contents).map_err(write_error(&path))?;
  }
  Ok(event)
}
