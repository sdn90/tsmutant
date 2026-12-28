use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use globset::{Glob, GlobBuilder};
use tempfile::TempDir;

use crate::modules::discovery::{
    AutoSourceInputs, SourceFiles, find_auto_source_files, find_source_files,
};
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

struct AutoProject {
    _directory: TempDir,
    root: ProjectRoot,
}

impl AutoProject {
    fn with(files: &[(&str, &str)]) -> Self {
        let names: Vec<_> = files.iter().map(|(name, _)| *name).collect();
        let (directory, root) = project_with(&names);
        for (name, text) in files {
            fs::write(root.path().join(name), text).unwrap();
        }
        Self {
            _directory: directory,
            root,
        }
    }

    fn paths(&self, names: &[&str]) -> Vec<PathBuf> {
        names
            .iter()
            .map(|name| self.root.path().join(name))
            .collect()
    }

    fn mutated(&self, inputs: AutoSourceInputs<'_>) -> Vec<String> {
        self.names(&find_auto_source_files(&self.root, inputs).unwrap())
    }

    fn names(&self, found: &SourceFiles) -> Vec<String> {
        found
            .mutated
            .keys()
            .map(|id| id.path().strip_prefix(self.root.path()).unwrap())
            .map(|inside| inside.to_str().unwrap().to_owned())
            .collect()
    }
}

#[test]
fn auto_discovery_uses_coverage_include_before_test_imports_and_changed_files() {
    let project = AutoProject::with(&[
        ("Gruntfile.js", "module.exports = {};"),
        ("vitest.config.ts", "export default {};"),
        ("tests/helper.mjs", "export const render = () => 1;"),
        ("js-new/math.ts", "export const one = 1;"),
        ("js-new/new-file.ts", "export const x = 1;"),
        (
            "js-new/math.test.ts",
            "import './math.ts'; import '../tests/helper.mjs';",
        ),
    ]);
    let from_imports = AutoSourceInputs {
        test_files: &project.paths(&["js-new/math.test.ts"]),
        ..AutoSourceInputs::default()
    };
    assert_eq!(project.mutated(from_imports), ["js-new/math.ts"]);

    let with_changes = AutoSourceInputs {
        changed_files: &project.paths(&["js-new/new-file.ts"]),
        ..from_imports
    };
    assert_eq!(
        project.mutated(with_changes),
        ["js-new/math.ts", "js-new/new-file.ts"]
    );

    let from_coverage = AutoSourceInputs {
        coverage_include: Some(&["js-new/**/*.ts".into()]),
        coverage_exclude: &["js-new/math.ts".into()],
        ..from_imports
    };
    assert_eq!(project.mutated(from_coverage), ["js-new/new-file.ts"]);
}

#[test]
fn auto_discovery_adds_the_imports_of_tests_to_the_files_below_src() {
    let project = AutoProject::with(&[
        ("src/App.tsx", "export const App = () => null;"),
        ("server/domain.ts", "import '../shared/types';"),
        ("server/domain.test.ts", "import './domain';"),
        ("server/unused.ts", "export {};"),
        ("shared/types.ts", "export const kinds = [];"),
    ]);
    let inputs = AutoSourceInputs {
        test_files: &project.paths(&["server/domain.test.ts"]),
        ..AutoSourceInputs::default()
    };
    assert_eq!(
        project.mutated(inputs),
        ["server/domain.ts", "shared/types.ts", "src/App.tsx"]
    );
}

#[test]
fn auto_discovery_accepts_project_scripts_that_only_vite_can_resolve() {
    let project = AutoProject::with(&[
        ("a.test.ts", "import 'virtual:math';"),
        ("lib/math.ts", "export const one = 1;"),
        ("lib/data.json", "{}"),
        ("lib/style.css", ""),
        ("node_modules/dep/index.js", "export {};"),
    ]);
    let test_files = project.paths(&["a.test.ts"]);
    let mut vitest_imports = project.paths(&[
        "a.test.ts",
        "lib/data.json",
        "lib/math.ts",
        "lib/style.css",
        "node_modules/dep/index.js",
    ]);
    vitest_imports.push("/outside/of/the/project.ts".into());
    let without_vite = AutoSourceInputs {
        test_files: &test_files,
        ..AutoSourceInputs::default()
    };
    assert!(matches!(
        find_auto_source_files(&project.root, without_vite),
        Err(BuildError::NothingToMutateAuto)
    ));
    let with_vite = AutoSourceInputs {
        vitest_imports: &vitest_imports,
        ..without_vite
    };
    assert_eq!(project.mutated(with_vite), ["lib/math.ts"]);
}

#[test]
fn coverage_exclude_applies_to_each_source_of_auto_discovery() {
    let project = AutoProject::with(&[
        ("a.test.ts", "import './lib/kept'; import './lib/a.gen';"),
        ("lib/kept.ts", "export {};"),
        ("lib/a.gen.ts", "export {};"),
        ("lib/b.gen.ts", "export {};"),
        ("lib/c.gen.ts", "export {};"),
        ("src/d.gen.ts", "export {};"),
    ]);
    let inputs = AutoSourceInputs {
        test_files: &project.paths(&["a.test.ts"]),
        vitest_imports: &project.paths(&["lib/b.gen.ts"]),
        changed_files: &project.paths(&["lib/c.gen.ts"]),
        ..AutoSourceInputs::default()
    };
    assert_eq!(
        project.mutated(inputs),
        [
            "lib/a.gen.ts",
            "lib/b.gen.ts",
            "lib/c.gen.ts",
            "lib/kept.ts",
            "src/d.gen.ts"
        ]
    );
    let excluding = AutoSourceInputs {
        coverage_exclude: &["**/*.gen.?(m)ts".into()],
        ..inputs
    };
    assert_eq!(project.mutated(excluding), ["lib/kept.ts"]);
}

#[test]
fn auto_discovery_leaves_out_helpers_from_each_source() {
    let helpers = [
        "lib/__fixtures__/user.ts",
        "lib/app.config.ts",
        "lib/setup.ts",
        "src/__mocks__/api.ts",
        "src/other.spec.ts",
        "src/setup.ts",
        "src/tests/render.ts",
    ];
    let files: Vec<_> = [
        (
            "a.test.ts",
            "import './src/app'; import './src/tests/render'; import './lib/setup';",
        ),
        ("src/app.ts", "export {};"),
    ]
    .into_iter()
    .chain(helpers.map(|name| (name, "export {};")))
    .collect();
    let project = AutoProject::with(&files);
    let inputs = AutoSourceInputs {
        test_files: &project.paths(&["a.test.ts"]),
        setup_files: &project.paths(&["lib/setup.ts", "src/setup.ts"]),
        vitest_imports: &project.paths(&helpers),
        changed_files: &project.paths(&helpers),
        ..AutoSourceInputs::default()
    };
    assert_eq!(project.mutated(inputs), ["src/app.ts"]);
}

#[test]
fn a_setup_file_is_mutated_only_when_a_pattern_names_it() {
    let project = AutoProject::with(&[
        ("math.ts", "export const one = 1;"),
        ("setup.ts", "export const ready = true;"),
        ("math.test.ts", "import './math'; import './setup';"),
    ]);
    let setup_files = project.paths(&["setup.ts"]);
    let inputs = AutoSourceInputs {
        test_files: &project.paths(&["math.test.ts"]),
        setup_files: &setup_files,
        changed_files: &setup_files,
        ..AutoSourceInputs::default()
    };
    assert_eq!(project.mutated(inputs), ["math.ts"]);
    let named = AutoSourceInputs {
        coverage_include: Some(&["*.ts".into()]),
        ..inputs
    };
    assert_eq!(project.mutated(named), ["math.ts", "setup.ts"]);
}
