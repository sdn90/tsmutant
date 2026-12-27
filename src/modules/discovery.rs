use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, FileType};
use std::path::{Path, PathBuf};

use globset::{Glob, GlobBuilder, GlobMatcher, GlobSet, GlobSetBuilder};
use oxc::span::SourceType;

use crate::modules::error::BuildError;
use crate::modules::format::ModuleFormat;
use crate::modules::graph::{ModuleContent, load_graph_with_aliases};
use crate::modules::manifest::ModuleId;
use crate::modules::project::{DEPENDENCY_DIRECTORY, ProjectRoot};
use crate::modules::resolve::ModuleAlias;
use crate::modules::spelling::spelled_as_on_disk;

const DEFAULT_AUTO_MUTATE: &str = "src/**";
const TEST_FILES: &str = "**/*.{test,spec}.{,c,m}[jt]s{,x}";
const CONFIG_FILES: &str = "**/*.config.{,c,m}[jt]s";
const SKIPPED_DIRECTORIES: [&str; 2] = [DEPENDENCY_DIRECTORY, ".git"];
const TEST_HELPER_DIRECTORIES: [&str; 6] = [
    "test",
    "tests",
    "__tests__",
    "__mocks__",
    "__fixtures__",
    "fixtures",
];

#[derive(Debug, Default, PartialEq, Eq)]
pub struct SourceFiles {
    pub tests: BTreeSet<ModuleId>,
    pub setup_files: BTreeSet<ModuleId>,
    pub mutated: BTreeMap<ModuleId, SourceType>,
}

impl SourceFiles {
    pub fn has(&self, file: &Path) -> bool {
        ModuleId::from_path(file)
            .is_some_and(|id| self.tests.contains(&id) || self.mutated.contains_key(&id))
    }

    pub fn with_test_files(self, listed: Vec<PathBuf>) -> Result<Self, BuildError> {
        let tests = listed
            .into_iter()
            .map(|listed| {
                let file = if self.has(&listed) {
                    listed
                } else {
                    spelled_as_on_disk(&listed)
                };
                ModuleId::from_path(&file).ok_or(BuildError::PathEncoding(file))
            })
            .collect::<Result<BTreeSet<_>, _>>()?;
        let mut mutated = self.mutated;
        mutated.retain(|id, _| !tests.contains(id));
        Ok(Self {
            tests,
            setup_files: self.setup_files,
            mutated,
        })
    }

    pub fn with_setup_files(self, listed: Vec<PathBuf>) -> Result<Self, BuildError> {
        let setup_files = listed
            .into_iter()
            .map(|file| ModuleId::from_path(&file).ok_or(BuildError::PathEncoding(file)))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            setup_files,
            ..self
        })
    }
}

pub fn find_source_files(
    root: &ProjectRoot,
    mutate: &[Glob],
    build_directory: Option<&Path>,
) -> Result<SourceFiles, BuildError> {
    let test_files = test_file_matcher();
    let mutate_set = glob_set(mutate);
    let mut found = SourceFiles::default();
    for Entry { path: file, kind } in entries_below(root.path(), build_directory)? {
        if !kind.is_file() {
            continue;
        }
        let inside = file.strip_prefix(root.path()).unwrap_or(&file);
        let is_test = test_files.is_match(inside);
        if !is_test && !mutate_set.is_match(inside) {
            continue;
        }
        let Some(ModuleFormat::Script(source_type)) = ModuleFormat::of(&file) else {
            continue;
        };
        let id = ModuleId::from_path(&file).ok_or(BuildError::PathEncoding(file))?;
        if is_test {
            found.tests.insert(id);
        } else {
            found.mutated.insert(id, source_type);
        }
    }
    if found.mutated.is_empty() {
        let globs: Vec<_> = mutate.iter().map(Glob::glob).collect();
        return Err(BuildError::NothingToMutate(globs.join(", ")));
    }
    Ok(found)
}

pub fn find_auto_source_files(
    root: &ProjectRoot,
    test_files: Vec<PathBuf>,
    setup_files: &[PathBuf],
    coverage_include: Option<&[String]>,
    coverage_exclude: &[String],
    extra_files: &[PathBuf],
    aliases: &[ModuleAlias],
) -> Result<SourceFiles, BuildError> {
    if let Some(patterns) = coverage_include {
        let include: Vec<Glob> = patterns
            .iter()
            .filter_map(|pattern| parse_vitest_glob(pattern))
            .collect();
        if !include.is_empty() {
            match find_source_files(root, &include, None) {
                Ok(found) => {
                    let exclude: Vec<Glob> = coverage_exclude
                        .iter()
                        .filter_map(|pattern| parse_vitest_glob(pattern))
                        .collect();
                    let exclude_set = glob_set(&exclude);
                    let mut sources = found.with_test_files(test_files.clone())?;
                    sources.mutated.retain(|id, _| {
                        let inside = id.path().strip_prefix(root.path()).unwrap_or(id.path());
                        !exclude_set.is_match(inside)
                    });
                    if !sources.mutated.is_empty() {
                        return Ok(sources);
                    }
                }
                Err(BuildError::NothingToMutate(_)) => {}
                Err(error) => return Err(error),
            }
        }
    }

    let default_glob = GlobBuilder::new(DEFAULT_AUTO_MUTATE)
        .literal_separator(true)
        .build()
        .expect("default mutate glob is valid");
    match find_source_files(root, &[default_glob], None) {
        Ok(found) => {
            let sources = found.with_test_files(test_files.clone())?;
            if !sources.mutated.is_empty() {
                return Ok(sources);
            }
        }
        Err(BuildError::NothingToMutate(_)) => {}
        Err(error) => return Err(error),
    }

    let test_matcher = test_file_matcher();
    let config_matcher = config_file_matcher();
    let is_excluded_helper = |file: &Path| {
        let inside = file.strip_prefix(root.path()).unwrap_or(file);
        setup_files.iter().any(|setup_file| setup_file == file)
            || test_matcher.is_match(inside)
            || config_matcher.is_match(inside)
            || inside.components().any(|component| {
                component
                    .as_os_str()
                    .to_str()
                    .is_some_and(|name| TEST_HELPER_DIRECTORIES.contains(&name))
            })
    };
    let mut sources = SourceFiles::default().with_test_files(test_files)?;

    for file in extra_files {
        if !root.owns(file) || is_excluded_helper(file) {
            continue;
        }
        let Some(ModuleFormat::Script(source_type)) = ModuleFormat::of(file) else {
            continue;
        };
        let id =
            ModuleId::from_path(file).ok_or_else(|| BuildError::PathEncoding(file.clone()))?;
        if !sources.tests.contains(&id) {
            sources.mutated.insert(id, source_type);
        }
    }

    let graph = load_graph_with_aliases(root, &sources, aliases)?;
    for (id, module) in &graph {
        if sources.tests.contains(id) || is_excluded_helper(id.path()) {
            continue;
        }
        if let ModuleContent::Script(script) = &module.content {
            sources.mutated.insert(id.clone(), script.source_type);
        }
    }

    if sources.mutated.is_empty() {
        return Err(BuildError::NothingToMutateAuto);
    }
    Ok(sources)
}

fn config_file_matcher() -> GlobMatcher {
    GlobBuilder::new(CONFIG_FILES)
        .literal_separator(true)
        .empty_alternates(true)
        .build()
        .expect("the config file pattern is valid")
        .compile_matcher()
}

fn parse_vitest_glob(pattern: &str) -> Option<Glob> {
    let trimmed = pattern.strip_prefix("./").unwrap_or(pattern);
    let mut converted = String::with_capacity(trimmed.len());
    let bytes = trimmed.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'?'
            && bytes.get(index + 1) == Some(&b'(')
            && let Some(end) = trimmed[index + 2..].find(')')
        {
            converted.push_str("{,");
            converted.push_str(&trimmed[index + 2..index + 2 + end].replace('|', ","));
            converted.push('}');
            index += 3 + end;
            continue;
        }
        let ch = trimmed[index..].chars().next()?;
        converted.push(ch);
        index += ch.len_utf8();
    }
    GlobBuilder::new(&converted)
        .literal_separator(true)
        .empty_alternates(true)
        .build()
        .ok()
}

pub fn scripts_below(
    root: &ProjectRoot,
    build_directory: &Path,
) -> Result<BTreeMap<ModuleId, SourceType>, BuildError> {
    let mut scripts = BTreeMap::new();
    for Entry { path: file, kind } in entries_below(root.path(), Some(build_directory))? {
        if !kind.is_file() {
            continue;
        }
        if let Some(ModuleFormat::Script(source_type)) = ModuleFormat::of(&file) {
            let id = ModuleId::from_path(&file).ok_or(BuildError::PathEncoding(file))?;
            scripts.insert(id, source_type);
        }
    }
    Ok(scripts)
}

fn test_file_matcher() -> GlobMatcher {
    GlobBuilder::new(TEST_FILES)
        .literal_separator(true)
        .empty_alternates(true)
        .build()
        .expect("the test file pattern is valid")
        .compile_matcher()
}

fn glob_set(globs: &[Glob]) -> GlobSet {
    let mut set = GlobSetBuilder::new();
    for glob in globs {
        set.add(glob.clone());
    }
    set.build().expect("each glob is valid")
}

pub struct Entry {
    pub path: PathBuf,
    pub kind: FileType,
}

pub fn entries_below(root: &Path, left_out: Option<&Path>) -> Result<Vec<Entry>, BuildError> {
    let left_out = left_out.and_then(|directory| fs::canonicalize(directory).ok());
    let mut entries = vec![];
    let mut directories = vec![root.to_owned()];
    while let Some(directory) = directories.pop() {
        let failed = |error| BuildError::file(&directory, error);
        for entry in fs::read_dir(&directory).map_err(failed)? {
            let entry = entry.map_err(failed)?;
            let kind = entry.file_type().map_err(failed)?;
            let path = entry.path();
            if left_out.as_ref() == Some(&path) {
                continue;
            }
            if kind.is_dir()
                && !SKIPPED_DIRECTORIES
                    .iter()
                    .any(|skipped| entry.file_name() == *skipped)
            {
                directories.push(path.clone());
            }
            entries.push(Entry { path, kind });
        }
    }
    Ok(entries)
}
