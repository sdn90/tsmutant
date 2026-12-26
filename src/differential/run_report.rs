use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;

use serde::Deserialize;
use serde::de::Error as _;

#[derive(Debug)]
pub struct RunReport {
    pub excluded_test_files: BTreeMap<String, String>,
    pub mutants: BTreeMap<NonZeroU32, RunMutant>,
}

#[derive(Debug)]
pub struct RunMutant {
    pub file: String,
    pub line: u32,
    pub mutator: String,
    pub replacement: String,
    pub reason: String,
    pub verdict: Verdict,
    pub covering: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Survived,
    NoCoverage,
    Killed(Witness),
    Timeout(Witness),
    NotChecked,
    Undecided,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Witness {
    pub test_file: String,
    pub covering_tests: BTreeSet<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReportFile {
    config: Config,
    files: BTreeMap<String, SourceFile>,
    test_files: BTreeMap<String, TestFile>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Config {
    excluded_test_files: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct SourceFile {
    mutants: Vec<ReportedMutant>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReportedMutant {
    id: String,
    mutator_name: String,
    replacement: String,
    location: Location,
    status: Status,
    #[serde(default)]
    status_reason: String,
    covered_by: Vec<String>,
    witness: Option<ReportedWitness>,
}

#[derive(Deserialize)]
struct Location {
    start: Position,
}

#[derive(Deserialize)]
struct Position {
    line: u32,
}

#[derive(Clone, Copy, Deserialize)]
enum Status {
    Killed,
    Timeout,
    Survived,
    NoCoverage,
    CompileError,
    RuntimeError,
    Ignored,
    Pending,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReportedWitness {
    test_file: String,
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

impl RunReport {
    pub fn parse(text: &str) -> Result<Self, serde_json::Error> {
        let report: ReportFile = serde_json::from_str(text)?;
        let mut tests: BTreeMap<&str, (&str, String)> = BTreeMap::new();
        for (file, TestFile { tests: in_file }) in &report.test_files {
            let ids: BTreeSet<&str> = in_file.iter().map(|test| test.name.as_str()).collect();
            for test in in_file {
                tests.insert(&test.id, (file, vitest_full_name(&test.name, &ids)));
            }
        }
        let mut mutants = BTreeMap::new();
        for (file, SourceFile { mutants: in_file }) in report.files {
            for mutant in in_file {
                let id = mutant.id.parse().map_err(serde_json::Error::custom)?;
                mutants.insert(id, RunMutant::new(file.clone(), mutant, &tests)?);
            }
        }
        Ok(Self {
            excluded_test_files: report.config.excluded_test_files,
            mutants,
        })
    }
}

impl RunMutant {
    fn new(
        file: String,
        mutant: ReportedMutant,
        tests: &BTreeMap<&str, (&str, String)>,
    ) -> Result<Self, serde_json::Error> {
        let mut covering: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for id in &mutant.covered_by {
            let (test_file, name) = tests
                .get(id.as_str())
                .ok_or_else(|| serde_json::Error::custom(format!("no test has the id {id}")))?;
            let names = covering.entry((*test_file).into()).or_default();
            names.insert(name.clone());
        }
        Ok(Self {
            file,
            line: mutant.location.start.line,
            mutator: mutant.mutator_name,
            replacement: mutant.replacement,
            reason: mutant.status_reason,
            verdict: Verdict::new(mutant.status, mutant.witness, &covering)?,
            covering,
        })
    }
}

impl Verdict {
    fn new(
        status: Status,
        witness: Option<ReportedWitness>,
        covering: &BTreeMap<String, BTreeSet<String>>,
    ) -> Result<Self, serde_json::Error> {
        let witness = || {
            let ReportedWitness { test_file } = witness
                .ok_or_else(|| serde_json::Error::custom("a detected mutant has no witness"))?;
            let covering_tests = covering.get(&test_file).cloned().ok_or_else(|| {
                serde_json::Error::custom(format!("the witness {test_file} has no covering test"))
            })?;
            Ok::<_, serde_json::Error>(Witness {
                test_file,
                covering_tests,
            })
        };
        Ok(match status {
            Status::Survived => Self::Survived,
            Status::NoCoverage => Self::NoCoverage,
            Status::Killed => Self::Killed(witness()?),
            Status::Timeout => Self::Timeout(witness()?),
            Status::Ignored => Self::NotChecked,
            Status::CompileError | Status::RuntimeError | Status::Pending => Self::Undecided,
        })
    }
}

fn vitest_full_name(id: &str, ids_in_file: &BTreeSet<&str>) -> String {
    let name = match id.rsplit_once(" #") {
        Some((name, number)) if number.parse::<u32>().is_ok() && ids_in_file.contains(name) => name,
        _ => id,
    };
    name.replace(" > ", " ")
}
