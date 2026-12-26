use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

use globset::{Glob, GlobBuilder};
use tempfile::TempDir;

use crate::modules::discovery::find_source_files;
use crate::modules::error::BuildError;
use crate::modules::manifest::ModuleId;
use crate::modules::project::ProjectRoot;

fn project_with(files: &[&str]) -> (TempDir, ProjectRoot) {
    let directory = TempDir::new().unwrap();
    for file in files {
        let path = directory.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }
    let root = ProjectRoot::open(directory.path()).unwrap();
    (directory, root)
}

fn globs(texts: &[&str]) -> Vec<Glob> {
    texts
        .iter()
        .map(|text| {
            GlobBuilder::new(text)
                .literal_separator(true)
                .build()
                .unwrap()
        })
        .collect()
}

fn tests_and_mutated(
    files: &[&str],
    mutate: &[&str],
    build_directory: Option<&str>,
) -> (Vec<String>, Vec<String>) {
    let (_directory, root) = project_with(files);
    let build_directory = build_directory.map(|name| root.path().join(name));
    let found = find_source_files(&root, &globs(mutate), build_directory.as_deref()).unwrap();
    let inside = |path: &Path| {
        let inside = path.strip_prefix(root.path()).unwrap();
        inside.to_str().unwrap().to_owned()
    };
    (
        found.tests.iter().map(|id| inside(id.path())).collect(),
        found.mutated.keys().map(|id| inside(id.path())).collect(),
    )
}

#[test]
fn test_files_follow_the_vitest_default_pattern() {
    let accepted = [
        ".hidden/a.test.ts",
        "a.spec.ts",
        "b.test.js",
        "deep/er/c.test.tsx",
        "dist/d.spec.jsx",
        "e.test.mjs",
        "f.test.cjs",
        "g.spec.mts",
        "h.spec.cts",
    ];
    let rejected = [
        ".git/a.test.ts",
        "a.spec.ts.snap",
        "a.tests.ts",
        "atest.ts",
        "b.test.json",
        "deep/node_modules/lib/a.test.ts",
        "node_modules/lib/a.test.ts",
        "test.ts",
    ];
    let files: Vec<_> = accepted
        .iter()
        .chain(&rejected)
        .chain(&["src/a.ts"])
        .copied()
        .collect();
    assert_eq!(tests_and_mutated(&files, &["src/**"], None).0, accepted);
}

#[test]
fn only_source_files_that_are_not_tests_are_mutated() {
    let files = [
        "a.ts",
        "src/a.ts",
        "src/a.spec.ts",
        "src/data.json",
        "src/deep/b.tsx",
        "src/node_modules/c.ts",
        "src/style.css",
        "src/types.d.ts",
        "src/types.d.mts",
    ];
    let (tests, mutated) = tests_and_mutated(&files, &["src/**"], None);
    assert_eq!(tests, ["src/a.spec.ts"]);
    assert_eq!(mutated, ["src/a.ts", "src/deep/b.tsx"]);
}

#[test]
fn a_mutate_star_stays_in_one_directory_and_globs_add_up() {
    let files = ["lib/a.ts", "lib/deep/b.ts", "src/c.ts", "other/d.ts"];
    let (_, mutated) = tests_and_mutated(&files, &["lib/*.ts", "src/**"], None);
    assert_eq!(mutated, ["lib/a.ts", "src/c.ts"]);
}

#[test]
fn an_earlier_build_directory_is_not_a_source() {
    let files = ["a.js", "out/modules/0.baseline.js"];
    let (_, mutated) = tests_and_mutated(&files, &["**/*.js"], Some("out"));
    assert_eq!(mutated, ["a.js"]);
}

#[test]
fn a_glob_that_matches_nothing_is_an_error() {
    let (_directory, root) = project_with(&["src/a.ts", "lib/a.spec.ts"]);
    let found = find_source_files(&root, &globs(&["lib/**"]), None);
    assert!(matches!(found, Err(BuildError::NothingToMutate(_))));
}

#[test]
fn listed_test_files_replace_the_default_ones_and_are_not_mutated() {
    let files = [
        "src/a.ts",
        "src/a.check.ts",
        "src/a.spec.ts",
        "src/b.spec.ts",
    ];
    let (_directory, root) = project_with(&files);
    let id = |name: &str| ModuleId::from_path(&root.path().join(name)).unwrap();
    let listed = ["src/a.check.ts", "src/a.spec.ts"];
    let found = find_source_files(&root, &globs(&["src/**"]), None)
        .unwrap()
        .with_test_files(listed.map(|name| root.path().join(name)).to_vec())
        .unwrap();
    assert_eq!(found.tests, listed.map(id).into());
    let mutated: Vec<_> = found.mutated.into_keys().collect();
    assert_eq!(mutated, [id("src/a.ts")]);
}

#[test]
fn a_listed_test_file_has_its_name_on_disk_and_a_symlink_stays_a_file_of_its_own() {
    let (_directory, root) = project_with(&["src/a.ts", "src/a.check.ts"]);
    let path = |name: &str| root.path().join(name);
    symlink(path("src/a.check.ts"), path("src/link.check.ts")).unwrap();
    let mut listed = vec![path("src/a.check.ts"), path("src/link.check.ts")];
    if path("SRC").exists() {
        listed[0] = path("SRC/a.check.ts");
    }
    let found = find_source_files(&root, &globs(&["src/**"]), None)
        .unwrap()
        .with_test_files(listed)
        .unwrap();
    let tests: Vec<_> = found.tests.iter().map(ModuleId::path).collect();
    assert_eq!(tests, [path("src/a.check.ts"), path("src/link.check.ts")]);
    let mutated: Vec<_> = found.mutated.keys().map(ModuleId::path).collect();
    assert_eq!(mutated, [path("src/a.ts")]);
}
