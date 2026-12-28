use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use rayon::prelude::*;
use serde_json::Value;

use crate::cache::digest::{Digest, FieldHasher};
use crate::cache::refusal::Refusal;
use crate::modules::discovery::{Entry, entries_below};
use crate::modules::project::ProjectRoot;

const PACKAGE: &str = "package.json";
const INSTALLED_VERSIONS: [&str; 10] = [
    "package-lock.json",
    "npm-shrinkwrap.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "bun.lock",
    "bun.lockb",
    "node_modules/.package-lock.json",
    "node_modules/.yarn-state.yml",
    "node_modules/.yarn-integrity",
    "node_modules/.modules.yaml",
];
const PREVIOUS_COMMAND_VARIABLE: &str = "_";
const SHELL_SESSION_VARIABLES: [&str; 11] = [
    "_",
    "SHLVL",
    "PWD",
    "OLDPWD",
    "TERM_SESSION_ID",
    "ITERM_SESSION_ID",
    "WINDOWID",
    "TMUX",
    "TMUX_PANE",
    "SSH_CLIENT",
    "SSH_CONNECTION",
];
const SETTINGS_OF_EACH_TEST_FILE: [&str; 3] = ["testFiles", "fileRefusals", "imports"];

pub fn program() -> Result<Digest, Refusal> {
    let program = env::current_exe().map_err(|_| Refusal::unreadable(Path::new("tsmutant")))?;
    file(&program)
}

pub fn settings(path: &Path) -> Result<Digest, Refusal> {
    let unreadable = || Refusal::unreadable(path);
    let bytes = fs::read(path).map_err(|_| unreadable())?;
    let mut settings: BTreeMap<String, Value> =
        serde_json::from_slice(&bytes).map_err(|_| unreadable())?;
    for name in SETTINGS_OF_EACH_TEST_FILE {
        settings.remove(name);
    }
    let mut hasher = FieldHasher::default();
    for (name, value) in settings {
        hasher.add(name).add(value.to_string());
    }
    Ok(hasher.finish())
}

pub fn packages_visible_from(place: &Path) -> Result<Digest, Refusal> {
    let mut hasher = FieldHasher::default();
    let mut has_versions = false;
    for directory in place.ancestors() {
        let mut add_if_present = |name: &str| -> Result<bool, Refusal> {
            let path = directory.join(name);
            let bytes = optional_file(&path)?;
            if let Some(bytes) = &bytes {
                hasher.add(path.as_os_str().as_encoded_bytes()).add(bytes);
            }
            Ok(bytes.is_some())
        };
        add_if_present(PACKAGE)?;
        for name in INSTALLED_VERSIONS {
            has_versions |= add_if_present(name)?;
        }
    }
    if has_versions {
        Ok(hasher.finish())
    } else {
        Err(Refusal::NoLockfile)
    }
}

pub fn environment_in_order() -> Digest {
    environment_digest(env::vars_os())
}

pub fn environment_digest(vars: impl IntoIterator<Item = (OsString, OsString)>) -> Digest {
    variables(
        vars.into_iter()
            .filter(|(name, _)| name != PREVIOUS_COMMAND_VARIABLE),
    )
}

pub fn environment_without_shell_session() -> Digest {
    let mut sorted: Vec<_> = env::vars_os()
        .filter(|(name, _)| {
            !SHELL_SESSION_VARIABLES
                .iter()
                .any(|session| name == session)
        })
        .collect();
    sorted.sort();
    variables(sorted)
}

fn variables(variables: impl IntoIterator<Item = (OsString, OsString)>) -> Digest {
    let mut hasher = FieldHasher::default();
    for (name, value) in variables {
        hasher
            .add(name.as_encoded_bytes())
            .add(value.as_encoded_bytes());
    }
    hasher.finish()
}

pub fn project_entries(
    project: &ProjectRoot,
    store: &Path,
    outputs: &[PathBuf],
) -> Result<Digest, Refusal> {
    let mut entries = entries_below(project.path(), Some(store))
        .map_err(|_| Refusal::unreadable(project.path()))?;
    entries.retain(|entry| !outputs.contains(&entry.path));
    entries.sort_by(|left, right| left.path.cmp(&right.path));
    let digests: Vec<_> = entries
        .par_iter()
        .map(project_entry)
        .collect::<Result<_, _>>()?;
    let mut hasher = FieldHasher::default();
    for digest in digests {
        hasher.add_digest(digest);
    }
    Ok(hasher.finish())
}

fn project_entry(Entry { path, kind }: &Entry) -> Result<Digest, Refusal> {
    let unreadable = |_| Refusal::unreadable(path);
    let kind_and_permissions = fs::symlink_metadata(path).map_err(unreadable)?.mode();
    let mut hasher = FieldHasher::default();
    hasher
        .add(path.as_os_str().as_encoded_bytes())
        .add(kind_and_permissions.to_le_bytes());
    if kind.is_file() {
        hasher.add_digest(file(path)?);
    } else if kind.is_symlink() {
        let target = fs::read_link(path).map_err(unreadable)?;
        hasher.add(target.as_os_str().as_encoded_bytes());
    }
    Ok(hasher.finish())
}

pub fn file(path: &Path) -> Result<Digest, Refusal> {
    fs::read(path)
        .map(|bytes| Digest::of(&bytes))
        .map_err(|_| Refusal::unreadable(path))
}

pub fn optional_file(path: &Path) -> Result<Option<Vec<u8>>, Refusal> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            Ok(None)
        }
        Err(_) => Err(Refusal::unreadable(path)),
    }
}
