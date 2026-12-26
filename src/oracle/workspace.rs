use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use tempfile::TempDir;

use crate::modules::manifest::ModuleId;
use crate::modules::project::{DEPENDENCY_DIRECTORY, ProjectRoot};
use crate::oracle::error::OracleError;

const CACHE_DIRECTORIES: [&str; 4] = [".vite", ".vite-temp", ".vitest", ".cache"];
const PROJECT: &str = "project";

pub type ModuleTexts = BTreeMap<ModuleId, String>;

#[derive(Debug, PartialEq, Eq)]
enum EntryState {
    Directory,
    File { bytes: u64, modified: SystemTime },
}

type ProjectState = BTreeMap<PathBuf, EntryState>;

pub struct Workspace<'p> {
    original: &'p ProjectRoot,
    copy: ProjectCopy,
}

struct ProjectCopy {
    directory: TempDir,
    root: PathBuf,
    pristine: ProjectState,
}

impl<'p> Workspace<'p> {
    pub fn create(original: &'p ProjectRoot) -> Result<Self, OracleError> {
        Ok(Self {
            original,
            copy: ProjectCopy::of(original.path())?,
        })
    }

    pub fn root(&self) -> &Path {
        &self.copy.root
    }

    pub fn scratch_directory(&self) -> &Path {
        self.copy.directory.path()
    }

    pub fn path_of(&self, module: &ModuleId) -> PathBuf {
        moved(module.path(), self.original.path(), self.root())
            .expect("a project module is below the project root")
    }

    pub fn original_path(&self, file: &Path) -> Option<PathBuf> {
        moved(file, self.root(), self.original.path())
    }

    pub fn with_texts<T>(
        &mut self,
        texts: &ModuleTexts,
        work: impl FnOnce(&Self) -> Result<T, OracleError>,
    ) -> Result<T, OracleError> {
        let mut originals = vec![];
        for (module, text) in texts {
            let path = self.path_of(module);
            originals.push(OriginalFile::read(path.clone())?);
            fs::write(&path, text).map_err(|error| OracleError::file(&path, error))?;
        }
        let result = work(self)?;
        for original in originals {
            original.restore()?;
        }
        self.reset()?;
        Ok(result)
    }

    fn reset(&mut self) -> Result<(), OracleError> {
        remove_caches(&self.copy.root)?;
        if state_of(&self.copy.root)? != self.copy.pristine {
            self.copy = ProjectCopy::of(self.original.path())?;
        }
        Ok(())
    }
}

struct OriginalFile {
    path: PathBuf,
    bytes: Vec<u8>,
    modified: SystemTime,
}

impl OriginalFile {
    fn read(path: PathBuf) -> Result<Self, OracleError> {
        let read = || Ok((fs::read(&path)?, fs::metadata(&path)?.modified()?));
        let (bytes, modified) = read().map_err(|error| OracleError::file(&path, error))?;
        Ok(Self {
            path,
            bytes,
            modified,
        })
    }

    fn restore(&self) -> Result<(), OracleError> {
        fs::write(&self.path, &self.bytes)
            .and_then(|()| File::options().write(true).open(&self.path))
            .and_then(|file| file.set_modified(self.modified))
            .map_err(|error| OracleError::file(&self.path, error))
    }
}

impl ProjectCopy {
    fn of(original: &Path) -> Result<Self, OracleError> {
        let failed = |error| OracleError::file(&std::env::temp_dir(), error);
        let directory = tempfile::Builder::new()
            .prefix("tsmutant-oracle-")
            .tempdir()
            .map_err(failed)?;
        let root = fs::canonicalize(directory.path())
            .map_err(failed)?
            .join(PROJECT);
        let copier = Copier {
            original,
            copy: &root,
        };
        copier.copy_directory(original, &root)?;
        let pristine = state_of(&root)?;
        Ok(Self {
            directory,
            root,
            pristine,
        })
    }
}

struct Copier<'p> {
    original: &'p Path,
    copy: &'p Path,
}

impl Copier<'_> {
    fn copy_directory(&self, from: &Path, to: &Path) -> Result<(), OracleError> {
        create_directory(to)?;
        for entry in entries(from)? {
            let target = to.join(entry.file_name());
            let path = entry.path();
            let failed = |error| OracleError::file(&path, error);
            let kind = entry.file_type().map_err(failed)?;
            if entry.file_name() == DEPENDENCY_DIRECTORY {
                let shared = fs::canonicalize(&path).map_err(failed)?;
                self.link_dependencies(&shared, &target)?;
            } else if entry.file_name() == ".git" {
                continue;
            } else if kind.is_dir() {
                self.copy_directory(&path, &target)?;
            } else if kind.is_symlink() {
                self.link(&path, &target)?;
            } else if kind.is_file() {
                fs::copy(&path, &target).map_err(failed)?;
            }
        }
        Ok(())
    }

    fn link_dependencies(&self, shared: &Path, to: &Path) -> Result<(), OracleError> {
        create_directory(to)?;
        for entry in entries(shared)? {
            let name = entry.file_name();
            let target = to.join(&name);
            let is_scope = name.as_encoded_bytes().starts_with(b"@") && entry.path().is_dir();
            if CACHE_DIRECTORIES.iter().any(|cache| name == *cache) {
                continue;
            } else if is_scope {
                self.link_dependencies(&entry.path(), &target)?;
            } else {
                self.link(&entry.path(), &target)?;
            }
        }
        Ok(())
    }

    fn link(&self, path: &Path, target: &Path) -> Result<(), OracleError> {
        let failed = |error| OracleError::file(path, error);
        let is_link = path.is_symlink();
        let destination = match fs::canonicalize(path) {
            Ok(file) if is_link => moved(&file, self.original, self.copy).unwrap_or(file),
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound && is_link => {
                fs::read_link(path).map_err(failed)?
            }
            Err(error) => return Err(failed(error)),
        };
        symlink(destination, target).map_err(failed)
    }
}

fn moved(file: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
    file.strip_prefix(from).ok().map(|inside| to.join(inside))
}

fn create_directory(directory: &Path) -> Result<(), OracleError> {
    fs::create_dir(directory).map_err(|error| OracleError::file(directory, error))
}

fn entries(directory: &Path) -> Result<Vec<fs::DirEntry>, OracleError> {
    fs::read_dir(directory)
        .and_then(Iterator::collect)
        .map_err(|error| OracleError::file(directory, error))
}

fn remove_caches(root: &Path) -> Result<(), OracleError> {
    for cache in CACHE_DIRECTORIES {
        let directory = root.join(DEPENDENCY_DIRECTORY).join(cache);
        match fs::remove_dir_all(&directory) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(OracleError::file(&directory, error));
            }
            _ => {}
        }
    }
    Ok(())
}

fn state_of(root: &Path) -> Result<ProjectState, OracleError> {
    let mut state = ProjectState::new();
    let mut directories = vec![root.to_owned()];
    while let Some(directory) = directories.pop() {
        for entry in entries(&directory)? {
            let path = entry.path();
            let failed = |error| OracleError::file(&path, error);
            let metadata = entry.metadata().map_err(failed)?;
            let entry_state = if metadata.is_dir() {
                directories.push(path.clone());
                EntryState::Directory
            } else {
                EntryState::File {
                    bytes: metadata.len(),
                    modified: metadata.modified().map_err(failed)?,
                }
            };
            state.insert(path, entry_state);
        }
    }
    Ok(state)
}
