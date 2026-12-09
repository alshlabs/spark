use std::io::Write;
use std::path::PathBuf;

use super::Limits;
use super::WorkflowArchiveError;
use super::pack;
use super::unpack;

const LIMITS: Limits = Limits {
  max_unpacked_bytes: 1024 * 1024,
  max_entries: 100,
};

fn temp_dir() -> PathBuf {
  std::env::temp_dir().join(uuid::Uuid::new_v4().to_string())
}

/// A tar.gz of `entries`, each a raw path, an entry type and contents, written without the path
/// checks `tar::Builder` applies.
fn archive(entries: &[(&str, tar::EntryType, &[u8])]) -> Vec<u8> {
  let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
    Vec::new(),
    flate2::Compression::default(),
  ));
  for (path, kind, contents) in entries {
    let mut header = tar::Header::new_old();
    let name = &mut header.as_old_mut().name;
    name.fill(0);
    name
      .get_mut(..path.len())
      .unwrap()
      .copy_from_slice(path.as_bytes());
    header.set_entry_type(*kind);
    header.set_size(u64::try_from(contents.len()).unwrap());
    header.set_mode(0o644);
    if matches!(kind, tar::EntryType::Symlink | tar::EntryType::Link) {
      header.set_link_name("../../outside").unwrap();
    }
    header.set_cksum();
    builder.append(&header, *contents).unwrap();
  }
  builder.into_inner().unwrap().finish().unwrap()
}

fn unpack_entries(
  entries: &[(&str, tar::EntryType, &[u8])]
) -> Result<PathBuf, WorkflowArchiveError> {
  let dest = temp_dir();
  unpack(&archive(entries), &dest, LIMITS).map(|_| dest)
}

#[test]
fn round_trips_a_workflow_folder_and_its_event() {
  let source = temp_dir();
  std::fs::create_dir_all(source.join("typescript_simple")).unwrap();
  std::fs::write(
    source.join("workflow.yaml"),
    "name: test\nnodes: []\nlinks: []\n",
  )
  .unwrap();
  std::fs::write(
    source.join("typescript_simple/1.ts"),
    "export default () => 1",
  )
  .unwrap();
  let image = [0x89, b'P', b'N', b'G', 0, 0xff, 0x00, 0x1a];
  std::fs::File::create(source.join("logo.png"))
    .unwrap()
    .write_all(&image)
    .unwrap();
  let event = serde_json::json!({ "body": { "hello": "world" } });

  let dest = temp_dir();
  let unpacked = unpack(&pack(&source, &event).unwrap(), &dest, LIMITS).unwrap();

  assert_eq!(unpacked, event);
  assert_eq!(
    std::fs::read_to_string(dest.join("workflow.yaml")).unwrap(),
    "name: test\nnodes: []\nlinks: []\n"
  );
  assert_eq!(
    std::fs::read_to_string(dest.join("typescript_simple/1.ts")).unwrap(),
    "export default () => 1"
  );
  assert_eq!(std::fs::read(dest.join("logo.png")).unwrap(), image);
}

#[test]
fn rejects_entries_that_could_escape_or_are_not_plain_files() {
  let event: (&str, tar::EntryType, &[u8]) = ("event.json", tar::EntryType::Regular, b"{}");
  for entry in [
    ("workflow/../escape.txt", tar::EntryType::Regular, &b"x"[..]),
    ("../escape.txt", tar::EntryType::Regular, b"x"),
    ("/tmp/escape.txt", tar::EntryType::Regular, b"x"),
    ("other/file.txt", tar::EntryType::Regular, b"x"),
    ("workflow", tar::EntryType::Regular, b"x"),
    ("workflow/link", tar::EntryType::Symlink, b""),
    ("workflow/hard", tar::EntryType::Link, b""),
    ("workflow/fifo", tar::EntryType::Fifo, b""),
  ] {
    let result = unpack_entries(&[event, entry]);
    assert!(
      matches!(result, Err(WorkflowArchiveError::UnsafeEntry { .. })),
      "{}: {result:?}",
      entry.0
    );
  }
}

#[test]
fn writes_nothing_when_an_entry_is_rejected() {
  let dest = temp_dir();
  let result = unpack(
    &archive(&[
      ("event.json", tar::EntryType::Regular, b"{}"),
      (
        "workflow/workflow.yaml",
        tar::EntryType::Regular,
        b"name: x",
      ),
      ("workflow/link", tar::EntryType::Symlink, b""),
    ]),
    &dest,
    LIMITS,
  );
  assert!(matches!(
    result,
    Err(WorkflowArchiveError::UnsafeEntry { .. })
  ));
  assert!(!dest.exists());
}

#[test]
fn requires_exactly_one_valid_event() {
  let yaml = (
    "workflow/workflow.yaml",
    tar::EntryType::Regular,
    &b"name: x"[..],
  );
  assert!(matches!(
    unpack_entries(&[yaml]),
    Err(WorkflowArchiveError::MissingEvent)
  ));
  assert!(matches!(
    unpack_entries(&[("event.json", tar::EntryType::Regular, b"{nope"), yaml]),
    Err(WorkflowArchiveError::InvalidEvent(_))
  ));
  assert!(matches!(
    unpack_entries(&[
      ("event.json", tar::EntryType::Regular, b"{}"),
      ("event.json", tar::EntryType::Regular, b"{}"),
    ]),
    Err(WorkflowArchiveError::DuplicateEvent)
  ));
}

#[test]
fn enforces_the_limits() {
  let big = vec![b'a'; 4096];
  let result = unpack(
    &archive(&[
      ("event.json", tar::EntryType::Regular, b"{}"),
      ("workflow/big.txt", tar::EntryType::Regular, &big),
    ]),
    &temp_dir(),
    Limits {
      max_unpacked_bytes: 2048,
      max_entries: 100,
    },
  );
  assert!(matches!(result, Err(WorkflowArchiveError::TooLarge(2048))));

  let result = unpack(
    &archive(&[
      ("event.json", tar::EntryType::Regular, b"{}"),
      ("workflow/1.txt", tar::EntryType::Regular, b"1"),
      ("workflow/2.txt", tar::EntryType::Regular, b"2"),
    ]),
    &temp_dir(),
    Limits {
      max_unpacked_bytes: 1024 * 1024,
      max_entries: 1,
    },
  );
  assert!(matches!(
    result,
    Err(WorkflowArchiveError::TooManyEntries(1))
  ));
}

#[test]
fn rejects_data_that_is_not_a_tar_gz() {
  assert!(matches!(
    unpack(b"not an archive", &temp_dir(), LIMITS),
    Err(WorkflowArchiveError::Corrupt(_))
  ));
}
