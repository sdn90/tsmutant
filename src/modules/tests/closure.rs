use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use globset::Glob;
use tempfile::TempDir;

use crate::modules::closure::{ImportClosure, test_file_closures};
use crate::modules::discovery::find_source_files;
use crate::modules::project::ProjectRoot;

fn closures(files: &[(&str, &str)]) -> BTreeMap<String, (BTreeSet<String>, bool)> {
    closures_with_setup_files(files, &[])
}

fn closures_with_setup_files(
    files: &[(&str, &str)],
    setup_files: &[&str],
) -> BTreeMap<String, (BTreeSet<String>, bool)> {
    let directory = TempDir::new().unwrap();
    for (name, text) in files {
        fs::write(directory.path().join(name), text).unwrap();
    }
    let root = ProjectRoot::open(directory.path()).unwrap();
    let listed = setup_files.iter().map(|name| root.path().join(name));
    let source_files = find_source_files(&root, &[Glob::new("**").unwrap()], None)
        .unwrap()
        .with_setup_files(listed.collect())
        .unwrap();
    let name = |path: &Path| path.file_name().unwrap().to_str().unwrap().to_owned();
    let names = |closure: ImportClosure| {
        let modules = closure.modules.iter().map(|id| name(id.path())).collect();
        (modules, closure.has_unsupported_import)
    };
    test_file_closures(&root, &source_files)
        .unwrap()
        .into_iter()
        .map(|(test_file, closure)| (name(test_file.path()), names(closure)))
        .collect()
}

#[test]
fn a_closure_holds_direct_indirect_and_cyclic_imports_of_its_test_file_only() {
    let closures = closures(&[
        ("a.spec.ts", "import { b } from './b'; b();"),
        ("other.spec.ts", "import './alone'; import './missing';"),
        ("b.ts", "import { c } from './c'; export const b = () => c;"),
        ("c.ts", "import { b } from './b'; export const c = () => b;"),
        ("alone.ts", "export {};"),
    ]);
    let set = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
    assert_eq!(
        closures["a.spec.ts"],
        (set(&["a.spec.ts", "b.ts", "c.ts"]), false)
    );
    assert_eq!(
        closures["other.spec.ts"],
        (set(&["alone.ts", "other.spec.ts"]), true)
    );
}

#[test]
fn each_closure_holds_the_imports_of_the_setup_files() {
    let files = [
        ("a.spec.ts", "import './b';"),
        ("other.spec.ts", "export {};"),
        ("b.ts", "export {};"),
        ("setup.ts", "import './c'; import './missing';"),
        ("c.ts", "export {};"),
    ];
    let closures = closures_with_setup_files(&files, &["setup.ts"]);
    let set = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
    assert_eq!(
        closures["a.spec.ts"],
        (set(&["a.spec.ts", "b.ts", "c.ts", "setup.ts"]), true)
    );
    assert_eq!(
        closures["other.spec.ts"],
        (set(&["c.ts", "other.spec.ts", "setup.ts"]), true)
    );
}

#[test]
fn a_file_that_two_spellings_open_is_one_module() {
    let files = [
        ("a.spec.ts", "import './age'; import './AGE';"),
        ("b.spec.ts", "import './cafe\u{301}'; import './caf\u{e9}';"),
        ("age.ts", "export {};"),
        ("cafe\u{301}.ts", "export {};"),
    ];
    let directory = TempDir::new().unwrap();
    fs::write(directory.path().join("cafe\u{301}.ts"), "").unwrap();
    for (test, module, other_spelling) in [
        ("a.spec.ts", "age.ts", "CAFE\u{301}.ts"),
        ("b.spec.ts", "cafe\u{301}.ts", "caf\u{e9}.ts"),
    ] {
        if directory.path().join(other_spelling).exists() {
            let expected = [test, module].map(String::from).into();
            assert_eq!(closures(&files)[test], (expected, false));
        }
    }
}
