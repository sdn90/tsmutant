use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::io::{Write, stderr};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde_json::Value;
use tempfile::TempDir;

use crate::node::run_node;
use crate::project::{Build, build};

const CORPUS_VARIABLE: &str = "TSMUTANT_CORPUS";
const FILE_WITHOUT_MUTANTS: &str = "src/index.ts";

struct Corpus {
    project: PathBuf,
    build: Build,
    _directory: TempDir,
}

fn corpus() -> Option<&'static Corpus> {
    static CORPUS: OnceLock<Option<Corpus>> = OnceLock::new();
    let corpus = CORPUS.get_or_init(|| {
        let project = PathBuf::from(std::env::var_os(CORPUS_VARIABLE)?);
        assert!(
            project.join("node_modules/vitest").is_dir(),
            "{CORPUS_VARIABLE} must name an es-toolkit checkout with node_modules"
        );
        let directory = TempDir::new().unwrap();
        let build = build(&project, &directory.path().join("build"), &[]);
        Some(Corpus {
            project,
            build,
            _directory: directory,
        })
    });
    if corpus.is_none() {
        let _ = writeln!(
            stderr(),
            "SKIPPED: set {CORPUS_VARIABLE} to an es-toolkit checkout with node_modules"
        );
    }
    corpus.as_ref()
}

fn list<'v>(value: &'v Value, field: &str) -> &'v [Value] {
    value[field].as_array().unwrap()
}

fn assert_empty(failures: &Value) {
    let failures = failures.as_array().unwrap();
    let shown = &failures[..failures.len().min(5)];
    assert!(
        failures.is_empty(),
        "{} failures: {shown:#?}",
        failures.len()
    );
}

fn files_in(directory: &Path) -> BTreeSet<OsString> {
    let entries = fs::read_dir(directory).unwrap();
    entries.map(|entry| entry.unwrap().file_name()).collect()
}

#[test]
fn each_body_compiles_in_node() {
    let Some(corpus) = corpus() else { return };
    let report = run_node("compile_bodies.mjs", &[&corpus.build.path]);
    assert_empty(&report["failures"]);
    let written = files_in(&corpus.build.path.join("modules")).len();
    assert_eq!(report["compiled"], written);
    assert!(written > 2000, "{written} bodies");
}

#[test]
fn both_builds_export_the_names_of_the_original_modules() {
    let Some(corpus) = corpus() else { return };
    let directory = TempDir::new().unwrap();
    let out = directory.path().join("build");
    let without_mutants = build(&corpus.project, &out, &[FILE_WITHOUT_MUTANTS]);
    assert_eq!(list(&without_mutants.manifest, "mutants").len(), 0);
    let report = run_node(
        "export_keys.mjs",
        &[&corpus.build.path, &without_mutants.path],
    );
    let _ = writeln!(stderr(), "exports: {report}");
    assert_empty(&report["failures"]);
    assert!(report["modules"].as_u64().unwrap() > 800);
    assert!(report["comparedWithoutMutants"].as_u64().unwrap() > 700);
}

#[test]
fn a_second_build_is_byte_equal() {
    let Some(corpus) = corpus() else { return };
    let directory = TempDir::new().unwrap();
    let second = build(&corpus.project, &directory.path().join("build"), &[]);
    let (first, second) = (&corpus.build.path, &second.path);
    let names = files_in(&first.join("modules"));
    assert_eq!(names, files_in(&second.join("modules")));
    let files = names.iter().map(|name| Path::new("modules").join(name));
    for file in files.chain(["manifest.json".into()]) {
        assert!(
            fs::read(first.join(&file)).unwrap() == fs::read(second.join(&file)).unwrap(),
            "{} differs",
            file.display()
        );
    }
}

#[test]
fn each_dependency_has_a_target_that_exists() {
    let Some(corpus) = corpus() else { return };
    let modules = list(&corpus.build.manifest, "modules");
    let ids: BTreeSet<_> = modules
        .iter()
        .map(|module| module["id"].as_str().unwrap())
        .collect();
    for module in modules {
        for dependency in list(module, "dependencies") {
            let target = |kind: &str| dependency[kind].as_str();
            let exists = match (target("module"), target("external"), target("builtin")) {
                (Some(id), None, None) => ids.contains(id),
                (None, Some(path), None) => Path::new(path).is_file(),
                (None, None, Some(name)) => name.starts_with("node:"),
                _ => false,
            };
            assert!(exists, "{}: {dependency}", module["id"]);
        }
    }
}

#[test]
fn dependencies_equal_those_of_vite_in_order() {
    let Some(corpus) = corpus() else { return };
    let project = corpus.project.canonicalize().unwrap();
    let report = run_node("vite_dependencies.mjs", &[&corpus.build.path, &project]);
    assert_empty(&report["failures"]);
    let modules = list(&corpus.build.manifest, "modules").len();
    assert_eq!(report["modules"], modules);
}

#[test]
fn mutant_ranges_partition_the_mutant_list() {
    let Some(corpus) = corpus() else { return };
    let mutants = list(&corpus.build.manifest, "mutants");
    let mut covered = 0;
    let ranges = list(&corpus.build.manifest, "modules")
        .iter()
        .filter(|module| !module["mutants"].is_null());
    for module in ranges {
        let first = module["mutants"]["first"].as_u64().unwrap();
        let count = module["mutants"]["count"].as_u64().unwrap();
        assert_eq!(first, covered + 1);
        for number in first..first + count {
            let mutant = &mutants[usize::try_from(number).unwrap() - 1];
            assert_eq!(mutant["id"], number);
            assert_eq!(mutant["module"], module["id"]);
        }
        covered += count;
    }
    assert_eq!(covered, mutants.len() as u64);
    assert!(covered > 10_000, "{covered} mutants");
}

fn numbers_after<'b>(body: &'b str, marker: &'b str) -> impl Iterator<Item = u64> + 'b {
    body.split(marker).skip(1).flat_map(|rest| {
        let end = rest.find([')', '?', '&', ';', '{']).unwrap_or(rest.len());
        rest[..end]
            .split([' ', ','])
            .filter_map(|word| word.parse::<f64>().ok())
            .map(|number| number as u64)
    })
}

#[test]
fn both_bodies_hold_exactly_the_mutant_numbers_of_the_manifest() {
    let Some(corpus) = corpus() else { return };
    for module in list(&corpus.build.manifest, "modules") {
        let expected: BTreeSet<_> = match module["mutants"]["first"].as_u64() {
            Some(first) => (first..first + module["mutants"]["count"].as_u64().unwrap()).collect(),
            None => BTreeSet::new(),
        };
        for (build, marker) in [
            ("mutant", "__tsmutant.active "),
            ("baseline", "__tsmutant.reach("),
        ] {
            let body = corpus.build.body(module, build);
            let found: BTreeSet<_> = numbers_after(&body, marker).collect();
            assert_eq!(found, expected, "{build} of {}", module["id"]);
        }
    }
}
