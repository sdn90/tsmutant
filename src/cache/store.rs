use std::cmp::Reverse;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use tempfile::NamedTempFile;

use crate::cache::digest::{Digest, FieldHasher};
use crate::cache::record::FileRecord;
use crate::modules::manifest::TestFileRecord;

const FORMAT: &str = "tsmutant results 2";
const RECORDS_OF_EACH_TEST_FILE: usize = 8;

pub struct RecordStore<'r>(&'r Path);

impl<'r> RecordStore<'r> {
    pub fn new(directory: &'r Path) -> Self {
        Self(directory)
    }

    pub fn find(
        &self,
        test_file: &TestFileRecord,
        base_key: Digest,
        observed_digest: impl Fn(&FileRecord) -> Option<Digest>,
    ) -> Option<FileRecord> {
        let directory = self.directory_of(test_file);
        let of_base_key = format!("{base_key}-");
        newest_records(&directory)
            .ok()?
            .into_iter()
            .filter_map(|path| Some((path.file_name()?.to_str()?.to_owned(), path)))
            .filter(|(name, _)| name.starts_with(&of_base_key))
            .take(RECORDS_OF_EACH_TEST_FILE)
            .find_map(|(name, path)| {
                let record = read_record(&path, &name)?;
                let digest = observed_digest(&record)?;
                (name == name_of(base_key, digest)).then_some(record)
            })
    }

    pub fn write(
        &self,
        test_file: &TestFileRecord,
        base_key: Digest,
        observed_digest: Digest,
        record: &FileRecord,
    ) -> io::Result<()> {
        let directory = self.directory_of(test_file);
        fs::create_dir_all(&directory)?;
        let name = name_of(base_key, observed_digest);
        let body = serde_json::to_vec(record)?;
        let mut file = NamedTempFile::new_in(&directory)?;
        file.write_all(header_of(&name, &body).as_bytes())?;
        file.write_all(b"\n")?;
        file.write_all(&body)?;
        file.persist(directory.join(name))?;
        remove_oldest_records(&directory)
    }

    fn directory_of(&self, test_file: &TestFileRecord) -> PathBuf {
        let path = test_file.module.path().as_os_str().as_encoded_bytes();
        let digest = match &test_file.spec {
            None => Digest::of(path),
            Some(spec) => FieldHasher::default()
                .add(path)
                .add(&spec.project)
                .add(&spec.pool)
                .add(&spec.environment)
                .add(&spec.config_digest)
                .finish(),
        };
        self.0.join(digest.to_string())
    }
}

fn name_of(base_key: Digest, observed_digest: Digest) -> String {
    format!("{base_key}-{observed_digest}")
}

fn read_record(path: &Path, name: &str) -> Option<FileRecord> {
    let bytes = fs::read(path).ok()?;
    let line_end = bytes.iter().position(|&byte| byte == b'\n')?;
    let (header, body) = (&bytes[..line_end], &bytes[line_end + 1..]);
    if header != header_of(name, body).as_bytes() {
        return None;
    }
    serde_json::from_slice(body).ok()
}

fn header_of(name: &str, body: &[u8]) -> String {
    let content = FieldHasher::default().add(name).add(body).finish();
    format!("{FORMAT} {content}")
}

fn newest_records(directory: &Path) -> io::Result<Vec<PathBuf>> {
    let mut records: Vec<(Reverse<SystemTime>, PathBuf)> = fs::read_dir(directory)?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let written = entry.metadata().ok()?.modified().ok()?;
            Some((Reverse(written), entry.path()))
        })
        .collect();
    records.sort();
    Ok(records.into_iter().map(|(_, path)| path).collect())
}

fn remove_oldest_records(directory: &Path) -> io::Result<()> {
    for record in newest_records(directory)?
        .into_iter()
        .skip(RECORDS_OF_EACH_TEST_FILE)
    {
        let _ = fs::remove_file(record);
    }
    Ok(())
}
