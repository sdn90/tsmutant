use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::modules::error::BuildError;

const MANIFEST: &str = "manifest.json";
const MODULES: &str = "modules";

pub struct StagedOutput<M> {
    destination: PathBuf,
    staging: PathBuf,
    manifest: PhantomData<fn(M)>,
}

impl<M: Serialize + DeserializeOwned> StagedOutput<M> {
    pub fn create(destination: &Path) -> Result<Self, BuildError> {
        if !can_replace::<M>(destination)? {
            return Err(BuildError::OutputOccupied(destination.into()));
        }
        let mut name = OsString::from(".");
        name.push(destination.file_name().unwrap_or_default());
        name.push(".tsmutant-partial");
        let staging = destination.with_file_name(name);
        remove_directory(&staging)?;
        let modules = staging.join(MODULES);
        fs::create_dir_all(&modules).map_err(|error| BuildError::file(&modules, error))?;
        Ok(Self {
            destination: destination.into(),
            staging,
            manifest: PhantomData,
        })
    }

    pub fn write(&self, name: &str, text: &str) -> Result<(), BuildError> {
        let path = self.staging.join(name);
        fs::write(&path, text).map_err(|error| BuildError::file(&path, error))
    }

    pub fn finish(self, manifest: &M) -> Result<(), BuildError> {
        let json = serde_json::to_string_pretty(manifest).expect("a manifest has only text keys");
        self.write(MANIFEST, &(json + "\n"))?;
        remove_directory(&self.destination)?;
        fs::rename(&self.staging, &self.destination)
            .map_err(|error| BuildError::file(&self.destination, error))
    }
}

impl<M> Drop for StagedOutput<M> {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.staging);
    }
}

fn remove_directory(directory: &Path) -> Result<(), BuildError> {
    match fs::remove_dir_all(directory) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(BuildError::file(directory, error))
        }
        _ => Ok(()),
    }
}

fn can_replace<M: DeserializeOwned>(directory: &Path) -> Result<bool, BuildError> {
    let mut entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(true),
        Err(error) => return Err(BuildError::file(directory, error)),
    };
    Ok(entries.next().is_none() || is_build_directory::<M>(directory))
}

fn is_build_directory<M: DeserializeOwned>(directory: &Path) -> bool {
    fs::read(directory.join(MANIFEST))
        .is_ok_and(|bytes| serde_json::from_slice::<M>(&bytes).is_ok())
}
