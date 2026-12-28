use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::num::NonZeroU32;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use globset::Glob;
use proptest::prelude::*;
use tempfile::TempDir;

use crate::cache::digest::Digest;
use crate::cache::inputs::{environment_digest, observed_env_digest, packages_visible_from};
use crate::cache::key::{FileKeys, KeyInputs, ProjectEntries};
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
use crate::workers::protocol::{EvidenceOutcome, ObservedInputs, RunLimit};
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
        self.with_inputs(mutated, fast_setup_files, stock, |inputs| inputs.read())
    }

    fn observed(&self, observed: &ObservedInputs) -> Result<Digest, Refusal> {
        self.with_inputs("src/**", &[], None, |inputs| {
            inputs.observed_digest(observed, &ProjectEntries::new())
        })
    }

    fn with_inputs<T>(
        &self,
        mutated: &str,
        fast_setup_files: &[&str],
        stock: Option<&StockLoads>,
        read: impl Fn(&KeyInputs<'_>) -> T,
    ) -> T {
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
        read(&KeyInputs::new(
            &root,
            &settings,
            &build,
            &store,
            vec![],
            files,
            stock.cloned(),
        ))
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
            by_spec: BTreeMap::new(),
        }
    }
}

#[test]
fn only_an_import_that_no_static_name_gives_has_no_key() {
    for (spec, expected) in [
        ("import './mutated'; import 'node:path';", None),
        ("import fs from 'node:fs'; fs; fetch;", None),
        ("process.getBuiltinModule('fs');", None),
        ("import './hop';", Some(Refusal::UnsupportedImport)),
        (
            "const a = './mutated'; import(a);",
            Some(Refusal::ComputedImport),
        ),
    ] {
        let refusal = Files::new(&[("src/a.spec.ts", spec)]).refusal();
        assert_eq!(refusal, expected, "{spec}");
    }
}

#[test]
fn a_refusal_comes_from_each_module_of_the_closure() {
    let project = Files::new(&[
        ("src/a.spec.ts", "import './first';"),
        ("src/first.ts", "import './second';"),
        ("src/second.ts", "const a = './mutated'; import(a);"),
    ]);
    assert_eq!(project.refusal(), Some(Refusal::ComputedImport));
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
fn the_base_key_of_a_fast_file_does_not_depend_on_files_that_are_not_modules() {
    let project = Files::new(&[
        ("node_modules/tool/index.js", "export default 1;"),
        ("src/a.spec.ts", "import a from 'tool'; a;"),
    ]);
    let before = project.keys();
    assert!(before[&TestFileId(0)].is_ok());
    project.write("data/input.txt", "new");
    assert_eq!(project.keys(), before);
}

#[test]
fn the_base_key_of_a_stock_file_depends_on_other_files_but_not_on_unrelated_modules() {
    let project = Files::new(&[
        (SPEC, "import './mutated';"),
        ("src/other.ts", "export const other = 1 + 1;"),
        ("vitest.config.ts", "export default {};"),
    ]);
    let loads = project.loads(&[], &[(SPEC, &[SPEC, "src/mutated.ts"])]);
    let key = || {
        let mut keys = project.keys_for(Some(&loads));
        keys.remove(&TestFileId(0)).unwrap().unwrap()
    };
    let before = key();
    project.write("src/other.ts", "export const other = 2 + 2;");
    assert_eq!(key(), before);
    project.write("vitest.config.ts", "export default { test: {} };");
    assert_ne!(key(), before);
}

fn reads(paths: &[&str]) -> ObservedInputs {
    ObservedInputs {
        fs_reads: paths.iter().map(|&path| path.into()).collect(),
        ..ObservedInputs::default()
    }
}

#[test]
fn an_observed_path_changes_the_digest_with_its_kind_content_and_permissions() {
    let project = Files::new(&[("data/age.txt", "18")]);
    let path = |name: &str| project.directory.path().join(name);
    let set_mode = |name: &str, mode| {
        fs::set_permissions(path(name), fs::Permissions::from_mode(mode)).unwrap();
    };
    let link = |target: &str| {
        let _ = fs::remove_file(path("link"));
        std::os::unix::fs::symlink(target, path("link")).unwrap();
    };
    let observed = reads(&["data", "data/age.txt", "fixtures", "link"]);
    let digest = || project.observed(&observed).unwrap();
    let mut seen = vec![digest()];
    let steps: [(&str, &dyn Fn()); 10] = [
        ("content", &|| drop(project.write("data/age.txt", "19"))),
        ("file mode", &|| set_mode("data/age.txt", 0o755)),
        ("new child", &|| drop(project.write("data/new.txt", ""))),
        ("directory mode", &|| set_mode("data", 0o700)),
        ("absent to directory", &|| {
            fs::create_dir(path("fixtures")).unwrap();
        }),
        ("directory to file", &|| {
            fs::remove_dir(path("fixtures")).unwrap();
            project.write("fixtures", "");
        }),
        ("dangling link", &|| link("target.txt")),
        ("link with a target", &|| {
            project.write("target.txt", "1");
        }),
        ("content of the target", &|| {
            project.write("target.txt", "2");
        }),
        ("another target with equal content", &|| {
            project.write("second.txt", "2");
            link("second.txt");
        }),
    ];
    for (name, step) in steps {
        assert_eq!(Some(&digest()), seen.last(), "before {name}");
        step();
        let after = digest();
        assert!(!seen.contains(&after), "{name}");
        seen.push(after);
    }
    project.write("not-observed.txt", "");
    assert_eq!(Some(&digest()), seen.last());
}

#[test]
fn an_observed_variable_changes_the_digest_and_another_variable_does_not() {
    let observed = ObservedInputs {
        env_keys: BTreeSet::from(["A".into(), "B".into()]),
        ..ObservedInputs::default()
    };
    let digest = |variables: &[(&str, &str)]| {
        let variables: BTreeMap<_, _> = variables.iter().copied().collect();
        observed_env_digest(&observed, |name| variables.get(name).map(Into::into))
    };
    let first = digest(&[("A", "1")]);
    assert_eq!(digest(&[("A", "1"), ("C", "3")]), first);
    for others in [
        &[("A", "2")][..],
        &[("B", "1")],
        &[("A", "1"), ("B", "")],
        &[],
    ] {
        assert_ne!(digest(others), first, "{others:?}");
    }
}

#[test]
fn only_a_list_of_the_environment_depends_on_each_variable() {
    let observed = |env_all| ObservedInputs {
        env_all,
        env_keys: BTreeSet::from(["TSMUTANT_ABSENT".into()]),
        ..ObservedInputs::default()
    };
    let absent = |_: &str| None;
    let all = environment_digest(std::env::vars_os());
    assert_eq!(observed_env_digest(&observed(true), absent), all);
    assert_ne!(observed_env_digest(&observed(false), absent), all);
}

#[test]
fn a_native_addon_makes_each_project_file_an_input() {
    let project = Files::new(&[("data/input.txt", "1")]);
    let without = ObservedInputs::default();
    let with = ObservedInputs {
        loaded_native_addon: true,
        ..ObservedInputs::default()
    };
    let digests = || [&without, &with].map(|observed| project.observed(observed).unwrap());
    let before = digests();
    assert_eq!(digests(), before);
    project.write("data/input.txt", "2");
    let after = digests();
    assert_eq!(after[0], before[0]);
    assert_ne!(after[1], before[1]);
}

#[test]
fn an_external_effect_has_no_digest_after_a_merge() {
    let effect = ObservedInputs {
        external_effect: Some("fetch".into()),
        ..ObservedInputs::default()
    };
    let mut merged = reads(&["data"]);
    merged.merge(&effect);
    merged.merge(&reads(&["other"]));
    let expected = Refusal::ExternalEffect("fetch".into());
    assert_eq!(Files::new(&[]).observed(&merged), Err(expected));
    assert_eq!(merged.fs_reads, reads(&["data", "other"]).fs_reads);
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
fn a_fast_file_whose_setup_file_has_a_computed_import_has_no_key() {
    for setup in ["const a = './reads'; import(a);", "import './reads';"] {
        let project = Files::new(&[
            (SPEC, "import './mutated';"),
            (SETUP, setup),
            ("test/reads.ts", "const a = './below'; import(a);"),
        ]);
        let expected = Err(Refusal::ComputedImport);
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
fn a_setup_file_with_an_import_that_no_static_name_gives_has_no_key() {
    let with_setup = |setup: &str| {
        let project = Files::new(&[
            (SPEC, "import './mutated';"),
            (SETUP, setup),
            ("test/reads.ts", "const a = './below'; import(a);"),
        ]);
        let loaded = [SPEC, "src/mutated.ts", SETUP, "test/reads.ts"];
        (project.path(SETUP), key_with_setup_file(&project, &loaded))
    };
    for (setup, expected) in [
        ("import './reads';", Refusal::ComputedImport),
        ("const a = './reads'; import(a);", Refusal::ComputedImport),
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
        (SETUP, "const a = './mutated'; import(a);"),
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
        outcomes.record(
            file,
            mutant,
            &SelectedTests::Whole,
            &outcome,
            Some(&ObservedInputs::default()),
        );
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

#[test]
fn an_observed_absent_absolute_path_changes_digest_when_created() {
    let project = Files::new(&[(SPEC, "import './mutated';")]);
    let outside = TempDir::new().unwrap();
    let probed = outside.path().join("content/routers");
    let observed = ObservedInputs {
        fs_reads: BTreeSet::from([probed.to_string_lossy().into_owned()]),
        ..ObservedInputs::default()
    };
    let absent = project.observed(&observed).unwrap();
    fs::create_dir_all(&probed).unwrap();
    let present = project.observed(&observed).unwrap();
    assert_ne!(absent, present);
}

#[test]
fn saving_refuses_a_file_whose_observed_input_changed_during_the_run() {
    use crate::baseline::file::{Baseline, MeasuredFile};
    use crate::baseline::run::CompletedRun;
    use crate::baseline::tests::{passed, run_of};
    use crate::cache::session::ResultCache;
    use serde_json::json;

    let project = Files::new(&[(SPEC, "import './mutated';"), ("input.txt", "before")]);
    let root = ProjectRoot::open(project.directory.path()).unwrap();
    let sources = find_source_files(&root, &[Glob::new("src/**").unwrap()], None).unwrap();
    let build = build_project(&root, &sources, &project.build.path().join("build")).unwrap();
    let settings = project.build.path().join("settings.json");
    fs::write(&settings, "{}").unwrap();
    let store = project.build.path().join("store");
    let file = TestFileId(0);
    let cache = ResultCache::open(
        &store,
        &root,
        &settings,
        &build,
        vec![],
        BTreeSet::from([file]),
        None,
    );
    let nothing = json!({
        "reached": [], "differing": [], "steps": 0, "evaluations": 0, "timers": 0,
        "isTimeSensitive": false,
    });
    let run: CompletedRun = run_of(&[passed("ok", &[1], &[1])], &nothing);
    let measured = MeasuredFile::from_two_runs(run.clone(), &run).unwrap();
    let baseline = Baseline {
        measured: BTreeMap::from([(file, measured)]),
        observed: BTreeMap::from([(
            file,
            ObservedInputs {
                fs_reads: BTreeSet::from(["input.txt".into()]),
                ..ObservedInputs::default()
            },
        )]),
        ..Baseline::default()
    };
    std::thread::sleep(std::time::Duration::from_millis(20));
    project.write("input.txt", "after");
    let saved = cache.save(|_| &baseline, &RunOutcomes::default(), &RunOutcomes::default());
    assert!(saved.written.is_ok());
    assert_eq!(saved.refusals.get(&file), Some(&Refusal::ChangedDuringRun));
}

#[test]
fn multi_project_specs_have_distinct_keys_store_buckets_and_refusals() {
    use crate::cache::record::{FileRecord, RecordedBaseline};
    use crate::cache::store::RecordStore;
    use crate::modules::manifest::SpecIdentity;
    use crate::workers::settings::{StockSpecEntry, StockSpecLoad};

    let project = Files::new(&[
        (SPEC, "import './mutated';"),
        (SETUP, "const a = './mutated'; import(a);"),
    ]);
    let root = ProjectRoot::open(project.directory.path()).unwrap();
    let spec_path = project.path(SPEC);
    let setup_path = project.path(SETUP);
    let spec_dom = SpecIdentity {
        project: "dom".into(),
        pool: "forks".into(),
        environment: "jsdom".into(),
        config_digest: "1111".into(),
    };
    let spec_node = SpecIdentity {
        project: "node".into(),
        pool: "forks".into(),
        environment: "node".into(),
        config_digest: "2222".into(),
    };
    let make_entry = |spec: &SpecIdentity| StockSpecEntry {
        path: spec_path.clone(),
        project: spec.project.clone(),
        pool: spec.pool.clone(),
        environment: spec.environment.clone(),
        config_digest: spec.config_digest.clone(),
    };
    let sources = find_source_files(&root, &[Glob::new("src/**").unwrap()], None)
        .unwrap()
        .with_specs(vec![make_entry(&spec_dom), make_entry(&spec_node)])
        .unwrap();
    let build = build_project(&root, &sources, &project.build.path().join("build")).unwrap();
    assert_eq!(build.manifest.test_files.len(), 2);

    let loaded_modules = LoadedModules::Modules {
        modules: vec![
            ModuleId::from_path(&spec_path).unwrap(),
            ModuleId::from_path(&project.path("src/mutated.ts")).unwrap(),
        ],
    };
    let make_load = |spec: &SpecIdentity, setup_files: Vec<PathBuf>, has_global_setup: bool| {
        StockSpecLoad {
            path: spec_path.clone(),
            project: spec.project.clone(),
            pool: spec.pool.clone(),
            environment: spec.environment.clone(),
            config_digest: spec.config_digest.clone(),
            imports: loaded_modules.clone(),
            setup_files,
            has_global_setup,
        }
    };
    let loads = StockLoads {
        setup_files: vec![setup_path.clone()],
        has_global_setup: true,
        by_test_file: BTreeMap::new(),
        by_spec: BTreeMap::from([
            (
                (spec_path.clone(), spec_dom.clone()),
                make_load(&spec_dom, vec![], false),
            ),
            (
                (spec_path.clone(), spec_node.clone()),
                make_load(&spec_node, vec![setup_path.clone()], true),
            ),
        ]),
    };
    let settings = project.build.path().join("settings.json");
    fs::write(&settings, "{}").unwrap();
    let store_dir = project.build.path().join("store");
    let keys = KeyInputs::new(
        &root,
        &settings,
        &build,
        &store_dir,
        vec![],
        BTreeSet::from([TestFileId(0), TestFileId(1)]),
        Some(loads),
    )
    .read();
    assert!(keys[&TestFileId(0)].is_ok());
    assert_eq!(keys[&TestFileId(1)], Err(Refusal::GlobalSetup));

    let loads_without_global = StockLoads {
        setup_files: vec![setup_path.clone()],
        has_global_setup: false,
        by_test_file: BTreeMap::new(),
        by_spec: BTreeMap::from([
            (
                (spec_path.clone(), spec_dom.clone()),
                make_load(&spec_dom, vec![], false),
            ),
            (
                (spec_path.clone(), spec_node.clone()),
                make_load(&spec_node, vec![setup_path], false),
            ),
        ]),
    };
    let keys = KeyInputs::new(
        &root,
        &settings,
        &build,
        &store_dir,
        vec![],
        BTreeSet::from([TestFileId(0), TestFileId(1)]),
        Some(loads_without_global),
    )
    .read();
    assert!(keys[&TestFileId(0)].is_ok());
    assert!(keys[&TestFileId(1)].is_err());

    let same_loads = StockLoads {
        setup_files: vec![],
        has_global_setup: false,
        by_test_file: BTreeMap::new(),
        by_spec: BTreeMap::from([
            (
                (spec_path.clone(), spec_dom.clone()),
                make_load(&spec_dom, vec![], false),
            ),
            (
                (spec_path.clone(), spec_node.clone()),
                make_load(&spec_node, vec![], false),
            ),
        ]),
    };
    let keys = KeyInputs::new(
        &root,
        &settings,
        &build,
        &store_dir,
        vec![],
        BTreeSet::from([TestFileId(0), TestFileId(1)]),
        Some(same_loads),
    )
    .read();
    let k0 = keys[&TestFileId(0)].clone().unwrap();
    let k1 = keys[&TestFileId(1)].clone().unwrap();
    assert_ne!(k0, k1);

    let store = RecordStore::new(&store_dir);
    let numbers = crate::cache::closure_numbers::ClosureNumbers::new(
        &build.closures[&build.manifest.test_files[0].module],
        &BTreeMap::new(),
    );
    let record = FileRecord::new(
        RecordedBaseline::Unsupported("a".into()),
        crate::cache::outcomes::FileOutcomes::default(),
        &numbers,
    )
    .unwrap();
    let d0 = Digest::of(b"0");
    store
        .write(&build.manifest.test_files[0], k0, d0, &record)
        .unwrap();
    assert!(
        store
            .find(&build.manifest.test_files[0], k0, |_| Some(d0))
            .is_some()
    );
    assert!(
        store
            .find(&build.manifest.test_files[1], k0, |_| Some(d0))
            .is_none()
    );
}
