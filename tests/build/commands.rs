use std::fs;

use serde_json::Value;

use crate::project::{Project, build, tsmutant};

const SOURCES: [(&str, &str); 3] = [
    ("src/a.ts", "export const a = true;"),
    ("src/b.ts", "export const b = 'text';"),
    ("src/a.spec.ts", "import { a } from './a'; a === true;"),
];

#[test]
fn the_mutants_command_prints_the_list_of_the_build() {
    let project = Project::new(&SOURCES);
    let root = project.root();
    let output = tsmutant(&["mutants", root.to_str().unwrap()]);
    assert!(output.status.success());
    let printed: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(printed.as_array().unwrap().len(), 2);
    assert_eq!(printed, project.build().manifest["mutants"]);
}

#[test]
fn a_new_build_leaves_no_file_of_the_last_one() {
    let project = Project::new(&SOURCES);
    let first = project.build();
    let bodies = || fs::read_dir(first.path.join("modules")).unwrap().count();
    assert_eq!(bodies(), 5);
    build(&project.root(), &first.path, &["src/b.ts"]);
    assert_eq!(bodies(), 4);
}

#[test]
fn a_directory_with_other_files_is_not_replaced() {
    let project = Project::new(&SOURCES);
    let root = project.root();
    let root = root.to_str().unwrap();
    let output = tsmutant(&["build", root, "--out", root]);
    assert!(!output.status.success());
    let errors = String::from_utf8(output.stderr).unwrap();
    assert!(errors.contains("is not an tsmutant build directory"));
    let kept = fs::read_to_string(project.root().join("src/a.ts")).unwrap();
    assert_eq!(kept, SOURCES[0].1);
}

#[test]
fn a_failed_build_names_each_bad_file_and_keeps_the_last_build() {
    let project = Project::new(&SOURCES);
    let build = project.build();
    let root = project.root();
    fs::write(root.join("src/a.ts"), "export const = ;").unwrap();
    fs::write(root.join("src/b.ts"), "let twice; let twice;").unwrap();
    let out = build.path.to_str().unwrap();
    let output = tsmutant(&["build", root.to_str().unwrap(), "--out", out]);
    assert!(!output.status.success());
    let errors = String::from_utf8(output.stderr).unwrap();
    assert!(
        errors.contains("src/a.ts") && errors.contains("src/b.ts"),
        "{errors}"
    );
    assert_eq!(
        crate::project::Build::open(&build.path).manifest,
        build.manifest
    );
    assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
}
