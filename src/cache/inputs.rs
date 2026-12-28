use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fs::{self, Metadata};
use std::io::{self, ErrorKind};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rayon::prelude::*;
use serde_json::Value;

use crate::cache::digest::{Digest, FieldHasher};
use crate::cache::refusal::Refusal;
use crate::modules::discovery::{Entry, entries_below};
use crate::modules::project::ProjectRoot;
use crate::workers::protocol::ObservedInputs;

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
const VARIABLES_OF_THE_RUNTIME: [&str; 21] = [
    "TZ",
    "LANG",
    "LANGUAGE",
    "NODE_ENV",
    "NODE_OPTIONS",
    "NODE_EXTRA_CA_CERTS",
    "NODE_PATH",
    "NODE_ICU_DATA",
    "NODE_REDIRECT_WARNINGS",
    "NODE_TLS_REJECT_UNAUTHORIZED",
    "NODE_DISABLE_COLORS",
    "FORCE_COLOR",
    "NO_COLOR",
    "VITEST",
    "CI",
    "TEST",
    "MODE",
    "BASE_URL",
    "DEV",
    "PROD",
    "SSR",
];
const PREFIXES_OF_THE_RUNTIME: [&str; 7] =
    ["LC_", "NODE_", "UV_", "V8_", "SSL_", "VITEST_", "VITE_"];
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

pub fn runtime_environment() -> Digest {
    let mut sorted: Vec<_> = env::vars_os()
        .filter(|(name, _)| name.to_str().is_some_and(is_of_the_runtime))
        .collect();
    sorted.sort();
    variables(sorted)
}

fn is_of_the_runtime(name: &str) -> bool {
    VARIABLES_OF_THE_RUNTIME.contains(&name)
        || PREFIXES_OF_THE_RUNTIME
            .iter()
            .any(|prefix| name.starts_with(prefix))
}

pub fn observed_env_digest(
    observed: &ObservedInputs,
    value_of: impl Fn(&str) -> Option<OsString>,
) -> Digest {
    if observed.env_all {
        return environment_in_order();
    }
    let mut hasher = FieldHasher::default();
    for key in &observed.env_keys {
        hasher.add(key);
        match value_of(key) {
            Some(value) => hasher.add("present").add(value.as_encoded_bytes()),
            None => hasher.add("absent"),
        };
    }
    hasher.finish()
}

pub fn variable(name: &str) -> Option<OsString> {
    let can_be_a_name = !name.is_empty() && !name.contains(['=', '\0']);
    can_be_a_name.then(|| env::var_os(name)).flatten()
}

pub fn observed_path_digest(project: &ProjectRoot, relative: &str) -> Result<Digest, Refusal> {
    let path = project.path().join(relative);
    let mut hasher = FieldHasher::default();
    let Some(metadata) = present(fs::symlink_metadata(&path), &path)? else {
        return Ok(hasher.add("absent").finish());
    };
    if !metadata.is_symlink() {
        add_content(&mut hasher, &path, &metadata)?;
        return Ok(hasher.finish());
    }
    let target = fs::read_link(&path).map_err(|_| Refusal::unreadable(&path))?;
    hasher
        .add("symlink")
        .add(target.as_os_str().as_encoded_bytes());
    match present(fs::metadata(&path), &path)? {
        Some(metadata) => add_content(&mut hasher, &path, &metadata)?,
        None => {
            hasher.add("dangling");
        }
    }
    Ok(hasher.finish())
}

fn add_content(hasher: &mut FieldHasher, path: &Path, metadata: &Metadata) -> Result<(), Refusal> {
    let unreadable = |_| Refusal::unreadable(path);
    let mode = metadata.mode().to_le_bytes();
    if metadata.is_dir() {
        let mut children = fs::read_dir(path)
            .and_then(|entries| {
                entries
                    .map(|entry| {
                        entry.and_then(|entry| Ok((entry.file_name(), entry.file_type()?)))
                    })
                    .collect::<io::Result<Vec<_>>>()
            })
            .map_err(unreadable)?;
        children.sort_by(|(left, _), (right, _)| left.cmp(right));
        hasher.add("dir").add(mode);
        for (name, kind) in children {
            hasher
                .add(name.as_encoded_bytes())
                .add([u8::from(kind.is_dir()), u8::from(kind.is_symlink())]);
        }
    } else if metadata.is_file() {
        hasher
            .add("file")
            .add(mode)
            .add(fs::read(path).map_err(unreadable)?);
    } else {
        return Err(Refusal::unreadable(path));
    }
    Ok(())
}

fn present<T>(result: io::Result<T>, path: &Path) -> Result<Option<T>, Refusal> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            Ok(None)
        }
        Err(_) => Err(Refusal::unreadable(path)),
    }
}

pub fn has_changed_since(path: &Path, time: SystemTime) -> bool {
    let is_newer = |metadata: Metadata| {
        let seconds = u64::try_from(metadata.ctime()).unwrap_or_default();
        let nanoseconds = u32::try_from(metadata.ctime_nsec()).unwrap_or_default();
        UNIX_EPOCH + Duration::new(seconds, nanoseconds) > time
    };
    let existing = path.ancestors().find_map(|place| {
        let itself = fs::symlink_metadata(place).ok()?;
        Some((itself, fs::metadata(place).ok()))
    });
    existing.is_some_and(|(itself, target)| is_newer(itself) || target.is_some_and(is_newer))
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
    is_left_out: impl Fn(&Path) -> bool,
) -> Result<Digest, Refusal> {
    let mut entries = entries_below(project.path(), Some(store))
        .map_err(|_| Refusal::unreadable(project.path()))?;
    entries.retain(|entry| !is_left_out(&entry.path));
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
    present(fs::read(path), path)
}
