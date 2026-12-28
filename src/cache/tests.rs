use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::num::NonZeroU32;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use globset::Glob;
use proptest::prelude::*;
use tempfile::TempDir;

use crate::cache::digest::Digest;
use crate::cache::inputs::{environment_digest, packages_visible_from};
use crate::cache::key::{FileKeys, KeyInputs};
use crate::cache::node_files::refuse_files_that_node_loads;
use crate::cache::outcomes::RunOutcomes;
use crate::cache::refusal::Refusal;
use crate::cache::setup_files::read_setup_files;
use crate::modules::build::build_project;
use crate::modules::discovery::find_source_files;
use crate::modules::manifest::ModuleId;
use crate::modules::project::ProjectRoot;
use crate::mutants::id::MutantId;
use crate::schedule::plan::SelectedTests;
use crate::suite::file::TestFileId;
use crate::workers::protocol::{EvidenceOutcome, RunLimit};
use crate::workers::settings::{LoadedModules, StockLoads};

struct Files {
    directory: TempDir,
    build: TempDir,
}

impl Files {
    fn new(files: &[(&str, &str)]) -> Self {
        let project = Self {
            directory: TempDir::new().unwrap(),
            build: TempDir::new().unwrap(),
        };
        project.write("package-lock.json", "{}");
        project.write("src/mutated.ts", "export const one = 1 + 1;");
        for (name, text) in files {
            project.write(name, text);
        }
        project
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.directory.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    fn keys(&self) -> FileKeys {
        self.keys_for(None)
    }

    fn keys_for(&self, stock: Option<&StockLoads>) -> FileKeys {
        self.keys_with_mutants_in("src/**", stock)
    }

    fn keys_with_mutants_in(&self, mutated: &str, stock: Option<&StockLoads>) -> FileKeys {
        self.keys_of_build(mutated, &[], stock)
    }

    fn fast_key_with_setup_file(&self, setup_file: &str) -> Result<Digest, Refusal> {
        self.keys_of_build("src/**", &[setup_file], None)
            .remove(&TestFileId(0))
            .unwrap()
    }

    fn keys_of_build(
        &self,
        mutated: &str,
        fast_setup_files: &[&str],
        stock: Option<&StockLoads>,
    ) -> FileKeys {
        let root = ProjectRoot::open(self.directory.path()).unwrap();
        let setup_files = fast_setup_files.iter().map(|name| self.path(name));
        let sources = find_source_files(&root, &[Glob::new(mutated).unwrap()], None)
            .unwrap()
            .with_setup_files(setup_files.collect())
            .unwrap();
        let build = build_project(&root, &sources, &self.build.path().join("build")).unwrap();
        let settings = self.build.path().join("settings.json");
        fs::write(&settings, "{}").unwrap();
        let store = self.build.path().join("store");
        let files: BTreeSet<_> = build
            .manifest
            .test_files
            .iter()
            .map(|file| TestFileId(file.id))
            .collect();
        KeyInputs::new(
            &root,
            &settings,
            &build,
            &store,
            vec![],
            files,
            stock.cloned(),
        )
        .read()
    }

    fn refusal(&self) -> Option<Refusal> {
        self.keys().remove(&TestFileId(0)).unwrap().err()
    }

    fn path(&self, name: &str) -> PathBuf {
        let root = fs::canonicalize(self.directory.path()).unwrap();
        root.join(name)
    }

    fn loads(&self, setup_files: &[&str], modules_by_test_file: &[(&str, &[&str])]) -> StockLoads {
        let loaded = |names: &[&str]| LoadedModules::Modules {
            modules: names
                .iter()
                .map(|name| ModuleId::from_path(&self.path(name)).unwrap())
                .collect(),
        };
        StockLoads {
            setup_files: setup_files.iter().map(|name| self.path(name)).collect(),
            has_global_setup: false,
            by_test_file: modules_by_test_file
                .iter()
                .map(|(test_file, modules)| (self.path(test_file), loaded(modules)))
                .collect(),
        }
    }
}

#[test]
fn a_test_file_that_can_read_other_data_has_no_key() {
    let refusal = |spec: &str| Files::new(&[("src/a.spec.ts", spec)]).refusal();
    let builtin = |name: &str| Some(Refusal::BuiltinReachesOutside(name.into()));
    let name = |name| Some(Refusal::NameReachesOutside(name));
    for (spec, expected) in [
        ("import './mutated'; import 'node:path';", None),
        ("process.env.A; import.meta.url;", None),
        ("// fetch('a')\nexport {};", None),
        (
            "import type { Stats } from 'node:fs'; export type A = Stats;",
            None,
        ),
        ("import fs from 'node:fs'; fs;", builtin("fs")),
        ("import('os');", builtin("os")),
        ("import './hop';", Some(Refusal::UnsupportedImport)),
        (
            "const a = './mutated'; import(a);",
            Some(Refusal::ComputedImport),
        ),
        ("globalThis['fetch']('a');", name("fetch")),
        ("process.getBuiltinModule('fs');", name("getBuiltinModule")),
        (
            "import { getBuiltinModule as load } from 'node:process'; load('fs');",
            name("getBuiltinModule"),
        ),
        (
            "import { 'loadEnvFile' as load } from 'node:process'; load();",
            name("loadEnvFile"),
        ),
        (
            "export { getBuiltinModule as load } from 'node:process';",
            name("getBuiltinModule"),
        ),
        ("process[`loadEnvFile`]();", name("loadEnvFile")),
        ("process.report.getReport();", name("getReport")),
        (
            "navigator.hardwareConcurrency;",
            name("hardwareConcurrency"),
        ),
        (
            "expect(1).toMatchFileSnapshot('a');",
            name("toMatchFileSnapshot"),
        ),
        (
            "require.resolve('vitest/package.json');",
            name("require.resolve"),
        ),
    ] {
        assert_eq!(refusal(spec), expected, "{spec}");
    }
}

#[test]
fn a_refusal_comes_from_each_module_of_the_closure() {
    let project = Files::new(&[
        ("src/a.spec.ts", "import './first';"),
        ("src/first.ts", "import './second';"),
        (
            "src/second.ts",
            "import fs from 'node:fs'; export const a = fs;",
        ),
    ]);
    let expected = Refusal::BuiltinReachesOutside("fs".into());
    assert_eq!(project.refusal(), Some(expected));
}

#[test]
fn a_package_that_is_linked_from_outside_node_modules_has_no_key() {
    let linked = TempDir::new().unwrap();
    fs::write(linked.path().join("index.js"), "export default 1;").unwrap();
    let project = Files::new(&[("src/a.spec.ts", "import a from 'linked'; a;")]);
    let modules = project.directory.path().join("node_modules");
    fs::create_dir(&modules).unwrap();
    std::os::unix::fs::symlink(linked.path(), modules.join("linked")).unwrap();
    assert!(matches!(project.refusal(), Some(Refusal::LinkedPackage(_))));
}

#[test]
fn only_a_file_that_imports_a_package_depends_on_all_project_files() {
    let project = Files::new(&[
        ("node_modules/tool/index.js", "export default 1;"),
        ("src/a.spec.ts", "import a from 'tool'; a;"),
        ("src/b.spec.ts", "import './mutated';"),
    ]);
    let before = project.keys();
    assert_eq!(project.keys(), before);
    project.write("data/input.txt", "new");
    let after = project.keys();
    let [with_package, alone] = [TestFileId(0), TestFileId(1)];
    assert!(after[&with_package].is_ok());
    assert_ne!(after[&with_package], before[&with_package]);
    assert_eq!(after[&alone], before[&alone]);
}

#[test]
fn a_file_that_only_imports_vite_plus_test_stays_in_module_surroundings() {
    let project = Files::new(&[
        (
            "node_modules/vite-plus/package.json",
            r#"{"name":"vite-plus","exports":{"./test":"./test.js"}}"#,
        ),
        (
            "node_modules/vite-plus/test.js",
            "export const it = () => {};",
        ),
        (
            "src/a.spec.ts",
            "import { it } from 'vite-plus/test'; import './mutated'; it;",
        ),
    ]);
    let before = project.keys();
    assert!(before[&TestFileId(0)].is_ok());
    project.write("data/input.txt", "new");
    let after = project.keys();
    assert_eq!(after[&TestFileId(0)], before[&TestFileId(0)]);
}

#[test]
fn equal_inputs_have_a_different_key_in_each_run_loop() {
    let project = Files::new(&[
        ("node_modules/tool/index.js", "export default 1;"),
        ("src/a.spec.ts", "import a from 'tool'; a;"),
    ]);
    let stock = project.loads(&[], &[("src/a.spec.ts", &[])]);
    let [in_fast, in_stock] = [project.keys(), project.keys_for(Some(&stock))];
    assert!(in_fast[&TestFileId(0)].is_ok());
    assert!(in_stock[&TestFileId(0)].is_ok());
    assert_ne!(in_fast, in_stock);
}

const SPEC: &str = "src/a.spec.ts";
const SETUP: &str = "test/setup.ts";

fn key_with_setup_file(project: &Files, modules: &[&str]) -> Result<Digest, Refusal> {
    let loads = project.loads(&[SETUP], &[(SPEC, modules)]);
    project
        .keys_for(Some(&loads))
        .remove(&TestFileId(0))
        .unwrap()
}

#[test]
fn the_key_of_a_stock_file_holds_the_modules_of_its_setup_file() {
    let project = Files::new(&[
        (SPEC, "import './mutated';"),
        (SETUP, "import './below';"),
        ("test/below.ts", "export const below = 1;"),
    ]);
    let loaded = [SPEC, "src/mutated.ts", SETUP, "test/below.ts"];
    let key = || key_with_setup_file(&project, &loaded).unwrap();
    let first = key();
    assert_eq!(key(), first);
    project.write(SETUP, "import './below'; globalThis.a = 1;");
    let with_other_setup = key();
    assert_ne!(with_other_setup, first);
    project.write("test/below.ts", "export const below = 2;");
    assert_ne!(key(), with_other_setup);
}

#[test]
fn the_key_of_a_fast_file_holds_the_modules_of_its_setup_file() {
    let project = Files::new(&[
        (SPEC, "import './mutated';"),
        (SETUP, "import './below';"),
        ("test/below.ts", "export const below = 1;"),
    ]);
    let key = || project.fast_key_with_setup_file(SETUP).unwrap();
    let first = key();
    assert_eq!(key(), first);
    project.write(SETUP, "import './below'; globalThis.a = 1;");
    let with_other_setup = key();
    assert_ne!(with_other_setup, first);
    project.write("test/below.ts", "export const below = 2;");
    assert_ne!(key(), with_other_setup);
}

#[test]
fn a_fast_file_whose_setup_file_can_read_other_data_has_no_key() {
    for setup in ["import fs from 'node:fs'; fs;", "import './reads';"] {
        let project = Files::new(&[
            (SPEC, "import './mutated';"),
            (SETUP, setup),
            ("test/reads.ts", "import 'node:fs';"),
        ]);
        let expected = Err(Refusal::BuiltinReachesOutside("fs".into()));
        assert_eq!(project.fast_key_with_setup_file(SETUP), expected, "{setup}");
    }
}

#[test]
fn the_digest_of_a_setup_file_changes_without_the_digest_of_the_project() {
    let project = Files::new(&[
        (SETUP, "import './below';"),
        ("test/below.ts", "export const below = 1;"),
    ]);
    let root = ProjectRoot::open(project.directory.path()).unwrap();
    let digest = || {
        read_setup_files(&root, &[project.path(SETUP)], &BTreeMap::new())
            .into_values()
            .map(|file| file.unwrap().modules)
            .collect::<Vec<_>>()
    };
    let first = digest();
    assert_eq!(digest(), first);
    project.write("test/below.ts", "export const below = 2;");
    let with_other_import = digest();
    assert_ne!(with_other_import, first);
    project.write(SETUP, "import './below'; globalThis.a = 1;");
    assert_ne!(digest(), with_other_import);
}

#[test]
fn a_setup_file_that_can_read_other_data_has_no_key() {
    let with_setup = |setup: &str| {
        let project = Files::new(&[
            (SPEC, "import './mutated';"),
            (SETUP, setup),
            ("test/reads.ts", "import 'node:fs';"),
        ]);
        let loaded = [SPEC, "src/mutated.ts", SETUP, "test/reads.ts"];
        (project.path(SETUP), key_with_setup_file(&project, &loaded))
    };
    let reads_files = || Refusal::BuiltinReachesOutside("fs".into());
    for (setup, expected) in [
        ("import fs from 'node:fs'; fs;", reads_files()),
        ("import './reads';", reads_files()),
        ("const a = './reads'; import(a);", Refusal::ComputedImport),
        ("fetch('a');", Refusal::NameReachesOutside("fetch")),
        ("import './hop';", Refusal::UnsupportedImport),
        ("import './style.css';", Refusal::UnsupportedImport),
        ("export const = ;", Refusal::NotAProjectModule),
    ] {
        let (file, key) = with_setup(setup);
        let reason = Box::new(expected);
        assert_eq!(key, Err(Refusal::SetupFile { file, reason }), "{setup}");
    }
}

#[test]
fn a_setup_file_that_is_not_a_project_module_has_no_key() {
    let elsewhere = TempDir::new().unwrap();
    let outside = fs::canonicalize(elsewhere.path()).unwrap().join("setup.ts");
    fs::write(&outside, "export {};").unwrap();
    let project = Files::new(&[
        (SPEC, "import './mutated';"),
        ("node_modules/tool/setup.js", "export {};"),
    ]);
    for setup_file in [
        project.path("test/missing.ts"),
        project.path("node_modules/tool/setup.js"),
        outside,
    ] {
        let mut loads = project.loads(&[], &[]);
        loads.setup_files = vec![setup_file.clone()];
        for loaded in [
            LoadedModules::Unknown,
            LoadedModules::Modules {
                modules: vec![ModuleId::from_path(&setup_file).unwrap()],
            },
        ] {
            loads.by_test_file = BTreeMap::from([(project.path(SPEC), loaded)]);
            let expected = Refusal::SetupFile {
                file: setup_file.clone(),
                reason: Box::new(Refusal::NotAProjectModule),
            };
            let keys = project.keys_for(Some(&loads));
            assert_eq!(keys[&TestFileId(0)], Err(expected));
        }
    }
}

#[test]
fn a_module_that_neither_the_test_file_nor_its_setup_file_names_is_refused() {
    let project = Files::new(&[
        (SPEC, "import './mutated';"),
        (SETUP, "export {};"),
        ("src/__mocks__/mutated.ts", "export const one = 3;"),
    ]);
    let loaded = [SPEC, "src/mutated.ts", SETUP, "src/__mocks__/mutated.ts"];
    let key = key_with_setup_file(&project, &loaded);
    assert_eq!(key, Err(Refusal::ImportOutsideGraph));
}

#[test]
fn only_the_test_files_that_load_a_setup_file_depend_on_it() {
    let project = Files::new(&[
        (SPEC, "import './mutated';"),
        ("src/b.spec.ts", "import './mutated';"),
        (SETUP, "import 'node:fs';"),
    ]);
    let loads = project.loads(
        &[SETUP],
        &[
            (SPEC, &[SPEC, SETUP]),
            ("src/b.spec.ts", &["src/b.spec.ts"]),
        ],
    );
    let keys = project.keys_for(Some(&loads));
    assert!(keys[&TestFileId(0)].is_err());
    assert!(keys[&TestFileId(1)].is_ok());
}

#[test]
fn a_global_setup_file_has_no_key() {
    let project = Files::new(&[(SPEC, "import './mutated';")]);
    let mut loads = project.loads(&[], &[(SPEC, &[SPEC])]);
    assert!(project.keys_for(Some(&loads))[&TestFileId(0)].is_ok());
    loads.has_global_setup = true;
    let keys = project.keys_for(Some(&loads));
    assert_eq!(keys[&TestFileId(0)], Err(Refusal::GlobalSetup));
}

#[test]
fn the_key_tells_if_a_module_that_only_the_setup_file_loads_has_mutants() {
    let project = Files::new(&[
        (SPEC, "export {};"),
        (SETUP, "import '../src/loaded';"),
        ("src/loaded.ts", "export const loaded = 1 + 1;"),
    ]);
    let loads = project.loads(&[SETUP], &[(SPEC, &[SPEC, SETUP, "src/loaded.ts"])]);
    let key = |mutated| {
        project
            .keys_with_mutants_in(mutated, Some(&loads))
            .remove(&TestFileId(0))
            .unwrap()
            .unwrap()
    };
    assert_ne!(key("src/**"), key("src/mutated.ts"));
}

#[test]
fn a_package_of_a_setup_file_brings_its_install_records() {
    let project = Files::new(&[
        (SPEC, "import './mutated';"),
        (SETUP, "import tool from 'tool'; tool;"),
        ("test/node_modules/tool/index.js", "export default 1;"),
    ]);
    let key = || key_with_setup_file(&project, &[SPEC, "src/mutated.ts", SETUP]).unwrap();
    let before = key();
    project.write("test/node_modules/.package-lock.json", "2");
    assert_ne!(key(), before);
}

#[test]
fn a_package_brings_the_install_records_that_node_can_find_from_its_place() {
    let elsewhere = TempDir::new().unwrap();
    let linked = elsewhere.path().join("node_modules/linked");
    fs::create_dir_all(&linked).unwrap();
    fs::write(linked.join("index.js"), "export default 1;").unwrap();
    let elsewhere_record = elsewhere.path().join("node_modules/.package-lock.json");
    fs::write(&elsewhere_record, "1").unwrap();
    let project = Files::new(&[
        ("src/nested/node_modules/tool/index.js", "export default 1;"),
        ("src/nested/a.spec.ts", "import tool from 'tool'; tool;"),
        (
            "src/nested/b.spec.ts",
            "import linked from 'linked'; linked;",
        ),
        ("src/nested/c.spec.ts", "import '../mutated';"),
    ]);
    let modules = project.directory.path().join("node_modules");
    fs::create_dir(&modules).unwrap();
    std::os::unix::fs::symlink(&linked, modules.join("linked")).unwrap();
    let files_with_other_keys = |change: &dyn Fn()| {
        let before = project.keys();
        assert!(before.values().all(Result::is_ok), "{before:?}");
        change();
        let after = project.keys();
        let changed = before.keys().filter(|file| before[file] != after[file]);
        changed.map(|file| file.0).collect::<Vec<_>>()
    };
    let nested = "src/nested/node_modules/.package-lock.json";
    assert_eq!(
        files_with_other_keys(&|| drop(project.write(nested, "2"))),
        [0]
    );
    let install_elsewhere = || fs::write(&elsewhere_record, "2").unwrap();
    assert_eq!(files_with_other_keys(&install_elsewhere), [1]);
}

#[test]
fn an_install_record_above_the_nearest_lockfile_is_in_the_key() {
    let workspace = TempDir::new().unwrap();
    let project = workspace.path().join("packages/app");
    fs::create_dir_all(&project).unwrap();
    fs::create_dir(workspace.path().join("node_modules")).unwrap();
    fs::write(project.join("package-lock.json"), "{}").unwrap();
    let before = packages_visible_from(&project).unwrap();
    let record = workspace.path().join("node_modules/.package-lock.json");
    fs::write(record, "{}").unwrap();
    assert_ne!(packages_visible_from(&project).unwrap(), before);
}

#[test]
fn a_package_can_observe_the_target_of_a_symlink_and_the_permissions_of_a_directory() {
    let project = Files::new(&[
        ("node_modules/tool/index.js", "export default 1;"),
        ("src/a.spec.ts", "import a from 'tool'; a;"),
        ("data/input.txt", ""),
    ]);
    let path = |name: &str| project.directory.path().join(name);
    std::os::unix::fs::symlink("one", path("link")).unwrap();
    let first = project.keys();
    fs::remove_file(path("link")).unwrap();
    std::os::unix::fs::symlink("two", path("link")).unwrap();
    let second = project.keys();
    assert_ne!(first, second);
    fs::set_permissions(path("data"), fs::Permissions::from_mode(0o500)).unwrap();
    assert_ne!(project.keys(), second);
}

#[test]
fn only_a_variable_that_can_make_node_load_an_unknown_file_is_refused() {
    let refused = |name: &str, value: &str| {
        let variables = [(name.into(), value.into())];
        refuse_files_that_node_loads(Path::new("/work/app"), variables).is_err()
    };
    for (name, value) in [
        ("NODE_OPTIONS", ""),
        ("NODE_OPTIONS", "--max_old_space_size=4096 --no-warnings"),
        (
            "NODE_PATH",
            "/work/node_modules:/work/app/node_modules/.pnpm/node_modules",
        ),
        ("NODE_ENV", "test"),
    ] {
        assert!(!refused(name, value), "{name}={value}");
    }
    for (name, value) in [
        ("NODE_OPTIONS", "--no-warnings -r ./a.cjs"),
        ("NODE_OPTIONS", "--import=./a.mjs"),
        ("NODE_OPTIONS", "\"--require=./a b.cjs\""),
        ("NODE_OPTIONS", "--experimental-loader ./a.mjs"),
        ("NODE_OPTIONS", "--env-file-if-exists=.env"),
        ("NODE_OPTIONS", "--experimental-default-config-file"),
        ("NODE_PATH", "/work/app/node_modules:/work/lib"),
        ("NODE_PATH", "/work/other/node_modules"),
        ("OPENSSL_CONF", "/etc/ssl/openssl.cnf"),
    ] {
        assert!(refused(name, value), "{name}={value}");
    }
}

#[test]
fn environment_digest_ignores_previous_command_and_tracks_order_and_shlvl() {
    let digest = |vars: &[(&str, &str)]| {
        environment_digest(
            vars.iter()
                .map(|&(name, value)| (name.into(), value.into())),
        )
    };
    let with_a = digest(&[("_", "a"), ("SHLVL", "3"), ("A", "1"), ("B", "2")]);
    let with_b = digest(&[("_", "b"), ("SHLVL", "3"), ("A", "1"), ("B", "2")]);
    let without = digest(&[("SHLVL", "3"), ("A", "1"), ("B", "2")]);
    assert_eq!(with_a, with_b);
    assert_eq!(with_a, without);
    let swapped = digest(&[("_", "a"), ("SHLVL", "3"), ("B", "2"), ("A", "1")]);
    assert_ne!(with_a, swapped);
    let other_level = digest(&[("_", "a"), ("SHLVL", "4"), ("A", "1"), ("B", "2")]);
    assert_ne!(with_a, other_level);
}

#[test]
fn an_outcome_that_depends_on_the_machine_load_is_not_kept() {
    let file = TestFileId(0);
    let mutant = Some(MutantId(NonZeroU32::MIN));
    let is_kept = |limit| {
        let mut outcomes = RunOutcomes::default();
        let outcome = EvidenceOutcome::OverBudget { limit };
        outcomes.record(file, mutant, &SelectedTests::Whole, &outcome);
        outcomes.find(file, mutant, &SelectedTests::Whole) == Some(&outcome)
    };
    assert!(!is_kept(RunLimit::WallClock));
    assert!(is_kept(RunLimit::Steps));
    assert!(is_kept(RunLimit::Timers));
}

const MODULES: usize = 5;

fn module_text(module: usize, version: u8, imports: &BTreeSet<usize>) -> String {
    let imports: String = imports
        .iter()
        .filter(|&&imported| imported != module)
        .map(|imported| format!("import './m{imported}';\n"))
        .collect();
    format!("{imports}export const value{module} = {version} + 1;\n")
}

fn reachable(from: usize, imports: &[BTreeSet<usize>]) -> BTreeSet<usize> {
    let mut reached = BTreeSet::from([from]);
    loop {
        let next: BTreeSet<_> = reached
            .iter()
            .flat_map(|&module| imports[module].iter().copied())
            .chain(reached.iter().copied())
            .collect();
        if next == reached {
            return reached;
        }
        reached = next;
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn a_key_changes_if_and_only_if_a_module_of_its_closure_changes(
        imports in prop::collection::vec(prop::collection::btree_set(0..MODULES, 0..3), MODULES),
        edited in 0..MODULES,
        version in 0_u8..3,
    ) {
        let project = Files::new(&[]);
        for (module, imported) in imports.iter().enumerate() {
            project.write(
                &format!("src/m{module}.ts"),
                &module_text(module, 0, imported),
            );
            project.write(
                &format!("src/t{module}.spec.ts"),
                &format!("import './m{module}';"),
            );
        }
        let before = project.keys();
        project.write(
            &format!("src/m{edited}.ts"),
            &module_text(edited, version, &imports[edited]),
        );
        let after = project.keys();
        let changed: BTreeMap<_, _> = (0..MODULES)
            .map(|test| {
                let file = TestFileId(u32::try_from(test).unwrap());
                (test, before[&file] != after[&file])
            })
            .collect();
        let expected: BTreeMap<_, _> = (0..MODULES)
            .map(|test| (test, version != 0 && reachable(test, &imports).contains(&edited)))
            .collect();
        prop_assert_eq!(changed, expected);
    }
}
