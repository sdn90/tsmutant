use std::fs;

use serde_json::{Value, json};

use crate::project::{Build, Project, instrument, tsmutant};

const SOURCES: [(&str, &str); 5] = [
    ("src/a.ts", "export const a: boolean = true;"),
    ("src/a.spec.ts", "import { a } from './a'; a === true;"),
    ("scripts/repeat.mjs", "while (next()) work();"),
    ("scripts/template.js", "export const = {{ name }};"),
    ("node_modules/library/index.js", "while (next()) work();"),
];

fn instrumented(project: &Project) -> Build {
    instrument(&project.root(), &project.root().join("out"), &[])
}

fn paths(project: &Project, ids: impl IntoIterator<Item = Value>) -> Vec<String> {
    let root = format!("{}/", project.root().display());
    let path = |id: Value| id.as_str().unwrap().strip_prefix(&root).unwrap().to_owned();
    ids.into_iter().map(path).collect()
}

#[test]
fn each_script_of_the_project_is_instrumented_or_named_as_unparsed() {
    let project = Project::new(&SOURCES);
    let build = instrumented(&project);
    let modules = build.manifest["modules"].as_array().unwrap();
    let ids = modules.iter().map(|module| module["id"].clone());
    assert_eq!(
        paths(&project, ids),
        ["scripts/repeat.mjs", "src/a.spec.ts", "src/a.ts"]
    );
    let unparsed = build.manifest["unparsedModules"].as_array().unwrap();
    assert_eq!(
        paths(&project, unparsed.iter().cloned()),
        ["scripts/template.js"]
    );
}

#[test]
fn a_mutated_module_keeps_its_types_and_has_a_text_for_each_build() {
    let project = Project::new(&SOURCES);
    let build = instrumented(&project);
    let module = build.module("/src/a.ts");
    assert_eq!(module["mutants"], json!({ "first": 1, "count": 1 }));
    let (baseline, mutant) = (&module["baseline"], &module["mutant"]);
    let mutant = build.text(&mutant["code"]);
    assert!(mutant.contains("a: boolean = __tsmutant.active === 1 ?"));
    assert!(
        build
            .text(&baseline["code"])
            .contains("__tsmutant.reach(1)")
    );
}

#[test]
fn a_loop_outside_the_mutated_files_counts_its_steps() {
    let project = Project::new(&SOURCES);
    let build = instrumented(&project);
    let module = build.module("/scripts/repeat.mjs");
    assert_eq!(module["baseline"], module["mutant"]);
    let text = build.text(&module["mutant"]["code"]);
    assert!(text.contains("++__tsmutant.steps > __tsmutant.budget"));
}

#[test]
fn the_source_map_holds_the_text_that_was_read() {
    let source = "\u{feff}export const a = 'é😀';\r\n";
    let project = Project::new(&[("src/a.ts", source)]);
    let build = instrumented(&project);
    let map = build.text(&build.module("/src/a.ts")["mutant"]["map"]);
    let map: Value = serde_json::from_str(&map).unwrap();
    assert_eq!(map["sourcesContent"], json!([source]));
}

#[test]
fn both_commands_number_the_mutants_equally() {
    let project = Project::new(&[
        (
            "src/a.ts",
            "export const a = (b: number) => b > 1 && b < 5;",
        ),
        ("src/b.ts", "export const b = 'text';"),
    ]);
    let instrumented = instrumented(&project);
    let output = tsmutant(&["mutants", project.root().to_str().unwrap()]);
    let mutants: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(instrumented.manifest["mutants"], mutants);
}

#[test]
fn a_mutated_file_that_does_not_parse_stops_the_command() {
    let project = Project::new(&SOURCES);
    let last = instrumented(&project);
    fs::write(project.root().join("src/a.ts"), "export const = ;").unwrap();
    let (root, out) = (project.root(), last.path.to_str().unwrap());
    let output = tsmutant(&["instrument", root.to_str().unwrap(), "--out", out]);
    assert!(!output.status.success());
    let errors = String::from_utf8(output.stderr).unwrap();
    assert!(errors.contains("src/a.ts"), "{errors}");
    assert_eq!(Build::open(&last.path).manifest, last.manifest);
}

#[test]
fn a_directory_of_the_build_command_is_not_replaced() {
    let project = Project::new(&SOURCES[..2]);
    let build = project.build();
    let (root, out) = (project.root(), build.path.to_str().unwrap());
    let output = tsmutant(&["instrument", root.to_str().unwrap(), "--out", out]);
    assert!(!output.status.success());
    assert_eq!(Build::open(&build.path).manifest, build.manifest);
}
