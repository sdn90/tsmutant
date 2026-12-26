use std::cmp::Reverse;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use tempfile::NamedTempFile;

use crate::cache::digest::{Digest, FieldHasher};
use crate::cache::record::FileRecord;
use crate::modules::manifest::ModuleId;

const FORMAT: &str = "tsmutant results 1";
const RECORDS_OF_EACH_TEST_FILE: usize = 8;

pub struct RecordStore<'r>(&'r Path);

impl<'r> RecordStore<'r> {
    pub fn new(directory: &'r Path) -> Self {
        Self(directory)
    }

    pub fn read(&self, test_file: &ModuleId, key: Digest) -> Option<FileRecord> {
        let bytes = fs::read(self.directory_of(test_file).join(key.to_string())).ok()?;
        let line_end = bytes.iter().position(|&byte| byte == b'\n')?;
        let (header, body) = (&bytes[..line_end], &bytes[line_end + 1..]);
        if header != header_of(key, body).as_bytes() {
            return None;
        }
        serde_json::from_slice(body).ok()
    }

    pub fn write(&self, test_file: &ModuleId, key: Digest, record: &FileRecord) -> io::Result<()> {
        let directory = self.directory_of(test_file);
        fs::create_dir_all(&directory)?;
        let body = serde_json::to_vec(record)?;
        let mut file = NamedTempFile::new_in(&directory)?;
        file.write_all(header_of(key, &body).as_bytes())?;
        file.write_all(b"\n")?;
        file.write_all(&body)?;
        file.persist(directory.join(key.to_string()))?;
        remove_oldest_records(&directory)
    }

    fn directory_of(&self, test_file: &ModuleId) -> PathBuf {
        let path = test_file.path().as_os_str().as_encoded_bytes();
        self.0.join(Digest::of(path).to_string())
    }
}

fn header_of(key: Digest, body: &[u8]) -> String {
    let content = FieldHasher::default().add_digest(key).add(body).finish();
    format!("{FORMAT} {content}")
}

fn remove_oldest_records(directory: &Path) -> io::Result<()> {
    let mut records: Vec<(Reverse<SystemTime>, PathBuf)> = fs::read_dir(directory)?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let written = entry.metadata().ok()?.modified().ok()?;
            Some((Reverse(written), entry.path()))
        })
        .collect();
    records.sort();
    for (_, record) in records.into_iter().skip(RECORDS_OF_EACH_TEST_FILE) {
        let _ = fs::remove_file(record);
    }
    Ok(())
}
