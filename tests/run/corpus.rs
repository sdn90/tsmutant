use std::collections::BTreeMap;

use crate::project::{Project, corpus};
use crate::report::{Location, Mutant, Report};

const STRYKER_REPORT: &str = "tests/fixtures/stryker_report_src_array.json";
const CRASHES_THE_STRYKER_RUNNER: &str = "src/array/windowed.ts";
const MUTANTS_IN_CASTS: [(&str, &str); 2] = [
    ("src/array/unzip.ts", "new Array()"),
    ("src/array/zipWith.ts", "rest.length + 1"),
];

type Key = (String, Location, String, String);

fn is_arrow(mutant: &Mutant) -> bool {
    mutant.mutator_name == "ArrowFunction"
}

fn without_layout(text: &str) -> String {
    text.replace("<T>", "")
        .replace('\'', "\"")
        .chars()
        .filter(|character| !character.is_whitespace() && !"();".contains(*character))
        .collect()
}

fn mutants_by_key(report: &Report) -> BTreeMap<Key, Mutant> {
    let mut mutants = BTreeMap::new();
    for (path, file) in &report.files {
        for mutant in file.mutants.iter().filter(|mutant| !is_arrow(mutant)) {
            let replacement = without_layout(&mutant.replacement);
            let mutator = mutant.mutator_name.clone();
            let key = (path.clone(), mutant.location, mutator, replacement);
            let before = mutants.insert(key, mutant.clone());
            assert!(before.is_none(), "{path} {}", mutant.replacement);
        }
    }
    mutants
}

fn arrow_statuses(report: &Report) -> BTreeMap<(String, u32), Vec<&'static str>> {
    let mut statuses: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (path, file) in &report.files {
        for mutant in file.mutants.iter().filter(|mutant| is_arrow(mutant)) {
            let line = (path.clone(), mutant.location.start.line);
            statuses.entry(line).or_default().push(class_of(mutant));
        }
    }
    statuses
}

fn class_of(mutant: &Mutant) -> &'static str {
    match mutant.status.as_str() {
        "Killed" | "Timeout" => "Detected",
        "Survived" => "Survived",
        "NoCoverage" => "NoCoverage",
        "RuntimeError" => "RuntimeError",
        other => panic!("{other} is no verdict"),
    }
}

#[test]
fn the_verdicts_for_the_array_functions_equal_those_of_stryker() {
    let Some(corpus) = corpus() else { return };
    let project = Project::with_dependencies_of(&corpus);
    for name in ["src", "package.json", "tsconfig.json", "vitest.config.mts"] {
        project.copy(&corpus.join(name));
    }
    let finished = project.run(&["--mutate", "src/array/*.ts"]);
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let stryker = std::fs::read(manifest.join(STRYKER_REPORT)).unwrap();
    let stryker: Report = serde_json::from_slice(&stryker).unwrap();

    assert_eq!(arrow_statuses(&finished.report), arrow_statuses(&stryker));

    let mut ours = mutants_by_key(&finished.report);
    let mut differences = vec![];
    for (key, reference) in mutants_by_key(&stryker) {
        let mutant = ours
            .remove(&key)
            .unwrap_or_else(|| panic!("no mutant {key:?}"));
        let classes = (class_of(&reference), class_of(&mutant));
        if classes.0 != classes.1 {
            differences.push((key.0, classes));
        }
    }
    assert_eq!(
        differences,
        [(
            CRASHES_THE_STRYKER_RUNNER.into(),
            ("RuntimeError", "Detected")
        )]
    );
    let only_ours: Vec<_> = ours
        .iter()
        .map(|((path, ..), mutant)| (path.as_str(), mutant.replacement.as_str()))
        .collect();
    assert_eq!(only_ours, MUTANTS_IN_CASTS);
}
