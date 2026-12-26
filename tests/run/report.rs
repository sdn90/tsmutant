use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::Deserialize;
use serde_json::Value;

const SCHEMA: &str = include_str!("../fixtures/mutation-testing-report-schema-3.9.0.json");

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub files: BTreeMap<String, SourceFile>,
    #[serde(default)]
    pub config: Value,
    #[serde(default)]
    test_files: BTreeMap<String, TestFile>,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct SourceFile {
    pub mutants: Vec<Mutant>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mutant {
    pub mutator_name: String,
    pub replacement: String,
    pub location: Location,
    pub status: String,
    #[serde(default)]
    pub status_reason: Option<String>,
    #[serde(default)]
    covered_by: Vec<String>,
    #[serde(default)]
    killed_by: Vec<String>,
    #[serde(default)]
    pub witness: Option<Witness>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Witness {
    pub test_file: String,
    pub selection: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
pub struct Location {
    pub start: Position,
    pub end: Position,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
pub struct Position {
    pub line: u32,
    pub column: u32,
}

#[derive(Deserialize)]
struct TestFile {
    tests: Vec<Test>,
}

#[derive(Deserialize)]
struct Test {
    id: String,
    name: String,
}

impl Report {
    pub fn read(path: &Path) -> Self {
        let report: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        let schema = serde_json::from_str(SCHEMA).unwrap();
        let errors: Vec<_> = jsonschema::validator_for(&schema)
            .unwrap()
            .iter_errors(&report)
            .map(|error| format!("{}: {error}", error.instance_path()))
            .collect();
        assert!(errors.is_empty(), "{errors:#?}");
        serde_json::from_value(report).unwrap()
    }

    pub fn mutant(&self, file: &str, mutator: &str, replacement: &str) -> &Mutant {
        let mut found = self.files[file]
            .mutants
            .iter()
            .filter(|mutant| mutant.mutator_name == mutator && mutant.replacement == replacement);
        let mutant = found
            .next()
            .unwrap_or_else(|| panic!("{file} has no {mutator} {replacement}"));
        assert!(found.next().is_none(), "{replacement} is ambiguous");
        mutant
    }

    pub fn killers(&self, mutant: &Mutant) -> Vec<String> {
        self.test_names(&mutant.killed_by)
    }

    pub fn covering_tests(&self, mutant: &Mutant) -> Vec<String> {
        self.test_names(&mutant.covered_by)
    }

    fn test_names(&self, ids: &[String]) -> Vec<String> {
        self.test_files
            .iter()
            .flat_map(|(file, tests)| tests.tests.iter().map(move |test| (file, test)))
            .filter(|(_, test)| ids.contains(&test.id))
            .map(|(file, test)| format!("{file} > {}", test.name))
            .collect()
    }
}
