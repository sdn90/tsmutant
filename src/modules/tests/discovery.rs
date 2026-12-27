use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

use globset::{Glob, GlobBuilder};
use tempfile::TempDir;

use crate::modules::discovery::{find_auto_source_files, find_source_files};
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

#[test]
fn auto_discovery_uses_coverage_include_then_src_then_test_imports_without_helpers() {
    let directory = TempDir::new().unwrap();
    let write = |name: &str, body: &str| {
        let path = directory.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    };
    write("Gruntfile.js", "module.exports = {};\n");
    write("vitest.config.ts", "export default {};\n");
    write("tests/helper.mjs", "export const render = () => 1;\n");
    write(
        "js-new/math.ts",
        "export const add = (a: number, b: number) => a + b;\n",
    );
    write("js-new/new-file.ts", "export const x = 1;\n");
    write(
        "js-new/math.test.ts",
        "import { add } from './math.ts';\nimport { render } from '../tests/helper.mjs';\nexport const ok = add(render(), 2);\n",
    );
    let root = ProjectRoot::open(directory.path()).unwrap();
    let test_file = root.path().join("js-new/math.test.ts");
    let relative = |found: &crate::modules::discovery::SourceFiles| -> Vec<String> {
        found
            .mutated
            .keys()
            .map(|id| {
                id.path()
                    .strip_prefix(root.path())
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .to_owned()
            })
            .collect()
    };

    let from_imports =
        find_auto_source_files(&root, vec![test_file.clone()], &[], None, &[], &[], &[]).unwrap();
    assert_eq!(relative(&from_imports), ["js-new/math.ts"]);

    let extra = vec![root.path().join("js-new/new-file.ts")];
    let with_extra =
        find_auto_source_files(&root, vec![test_file.clone()], &[], None, &[], &extra, &[]).unwrap();
    assert_eq!(
        relative(&with_extra),
        ["js-new/math.ts", "js-new/new-file.ts"]
    );

    let include = vec!["js-new/**/*.ts".into()];
    let exclude = vec!["js-new/new-file.ts".into()];
    let from_coverage =
        find_auto_source_files(&root, vec![test_file], &[], Some(&include), &exclude, &[], &[])
            .unwrap();
    assert_eq!(relative(&from_coverage), ["js-new/math.ts"]);
}

#[test]
fn a_setup_file_is_mutated_only_when_a_pattern_names_it() {
    let directory = TempDir::new().unwrap();
    let write = |name: &str, body: &str| fs::write(directory.path().join(name), body).unwrap();
    write("math.ts", "export const one = 1;\n");
    write("setup.ts", "export const ready = true;\n");
    write("math.test.ts", "import './math';\nimport './setup';\n");
    let root = ProjectRoot::open(directory.path()).unwrap();
    let path = |name: &str| root.path().join(name);
    let id = |name: &str| ModuleId::from_path(&path(name)).unwrap();
    let setup_files = [path("setup.ts")];
    let mutated = |include: Option<&[String]>| -> Vec<_> {
        find_auto_source_files(
            &root,
            vec![path("math.test.ts")],
            &setup_files,
            include,
            &[],
            &setup_files,
            &[],
        )
        .unwrap()
        .mutated
        .into_keys()
        .collect()
    };
    assert_eq!(mutated(None), [id("math.ts")]);
    let include = ["*.ts".to_owned()];
    assert_eq!(mutated(Some(&include)), [id("math.ts"), id("setup.ts")]);
}
