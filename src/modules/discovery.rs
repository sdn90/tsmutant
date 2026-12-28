use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, FileType};
use std::path::{Path, PathBuf};

use globset::{Glob, GlobBuilder, GlobMatcher, GlobSet, GlobSetBuilder};
use oxc::span::SourceType;

use crate::modules::error::BuildError;
use crate::modules::format::ModuleFormat;
use crate::modules::graph::load_graph_with_aliases;
use crate::modules::manifest::{ModuleId, SpecIdentity};
use crate::modules::project::{DEPENDENCY_DIRECTORY, ProjectRoot};
use crate::modules::resolve::ModuleAlias;
use crate::modules::spelling::spelled_as_on_disk;
use crate::workers::settings::StockSpecEntry;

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
    pub specs: Vec<(ModuleId, SpecIdentity)>,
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
            specs: vec![],
            setup_files: self.setup_files,
            mutated,
        })
    }

    pub fn with_specs(self, listed: Vec<StockSpecEntry>) -> Result<Self, BuildError> {
        let mut tests = BTreeSet::new();
        let mut specs = BTreeSet::new();
        for entry in listed {
            let spec = entry.spec_identity();
            let file = if self.has(&entry.path) {
                entry.path
            } else {
                spelled_as_on_disk(&entry.path)
            };
            let id = ModuleId::from_path(&file).ok_or(BuildError::PathEncoding(file))?;
            tests.insert(id.clone());
            specs.insert((id, spec));
        }
        let mut mutated = self.mutated;
        mutated.retain(|id, _| !tests.contains(id));
        Ok(Self {
            tests,
            specs: specs.into_iter().collect(),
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

#[derive(Clone, Copy, Default)]
pub struct AutoSourceInputs<'a> {
    pub test_files: &'a [PathBuf],
    pub setup_files: &'a [PathBuf],
    pub coverage_include: Option<&'a [String]>,
    pub coverage_exclude: &'a [String],
    pub vitest_imports: &'a [PathBuf],
    pub changed_files: &'a [PathBuf],
    pub aliases: &'a [ModuleAlias],
}

pub fn find_auto_source_files(
    root: &ProjectRoot,
    inputs: AutoSourceInputs<'_>,
) -> Result<SourceFiles, BuildError> {
    let inside = |file: &Path| file.strip_prefix(root.path()).unwrap_or(file).to_owned();
    let coverage_exclude = glob_set(&parse_vitest_globs(inputs.coverage_exclude));
    let include = parse_vitest_globs(inputs.coverage_include.unwrap_or_default());
    if !include.is_empty() {
        let mut sources = find_source_files_or_none(root, &include)?
            .with_test_files(inputs.test_files.to_vec())?;
        sources
            .mutated
            .retain(|id, _| !coverage_exclude.is_match(inside(id.path())));
        if !sources.mutated.is_empty() {
            return Ok(sources);
        }
    }

    let mut sources = SourceFiles::default().with_test_files(inputs.test_files.to_vec())?;
    let graph = load_graph_with_aliases(root, &sources, inputs.aliases)?;
    let default_glob = GlobBuilder::new(DEFAULT_AUTO_MUTATE)
        .literal_separator(true)
        .build()
        .expect("default mutate glob is valid");
    let below_src = find_source_files_or_none(root, &[default_glob])?.mutated;
    let candidates: BTreeSet<&Path> = inputs
        .vitest_imports
        .iter()
        .chain(inputs.changed_files)
        .map(PathBuf::as_path)
        .chain(graph.keys().chain(below_src.keys()).map(ModuleId::path))
        .collect();

    let test_matcher = test_file_matcher();
    let config_matcher = config_file_matcher();
    let is_excluded_helper = |file: &Path| {
        let inside = inside(file);
        inputs
            .setup_files
            .iter()
            .any(|setup_file| setup_file == file)
            || test_matcher.is_match(&inside)
            || config_matcher.is_match(&inside)
            || inside.components().any(|component| {
                component
                    .as_os_str()
                    .to_str()
                    .is_some_and(|name| TEST_HELPER_DIRECTORIES.contains(&name))
            })
    };
    for file in candidates {
        if !root.owns(file) || is_excluded_helper(file) || coverage_exclude.is_match(inside(file)) {
            continue;
        }
        let Some(ModuleFormat::Script(source_type)) = ModuleFormat::of(file) else {
            continue;
        };
        let id =
            ModuleId::from_path(file).ok_or_else(|| BuildError::PathEncoding(file.to_owned()))?;
        if !sources.tests.contains(&id) {
            sources.mutated.insert(id, source_type);
        }
    }

    if sources.mutated.is_empty() {
        return Err(BuildError::NothingToMutateAuto);
    }
    Ok(sources)
}

fn find_source_files_or_none(
    root: &ProjectRoot,
    mutate: &[Glob],
) -> Result<SourceFiles, BuildError> {
    match find_source_files(root, mutate, None) {
        Err(BuildError::NothingToMutate(_)) => Ok(SourceFiles::default()),
        found => found,
    }
}

fn parse_vitest_globs(patterns: &[String]) -> Vec<Glob> {
    patterns
        .iter()
        .filter_map(|pattern| parse_vitest_glob(pattern))
        .collect()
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
