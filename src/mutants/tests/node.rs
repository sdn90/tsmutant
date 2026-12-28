use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;

use oxc::allocator::{Allocator, CloneIn};
use oxc::ast::ast::Program;
use oxc::semantic::SemanticBuilder;
use oxc::transformer::{TransformOptions, Transformer};
use serde_json::{Value, json};

use crate::mutants::instrument::{baseline_build, mutant_build, unified_build};
use crate::mutants::reference::reference_mutant;
use crate::mutants::source;
use crate::mutants::tests::sources::{parse_as, sites};

const NODE_PROCESSES: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Strict,
    Sloppy,
    Module,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Strict => "strict",
            Mode::Sloppy => "sloppy",
            Mode::Module => "module",
        }
    }
}

pub struct Fixture<'t> {
    pub name: &'t str,
    pub mode: Mode,
    pub source: String,
    pub inputs: Vec<String>,
}

#[derive(Debug)]
pub struct Report {
    pub name: String,
    pub violations: Vec<String>,
    pub unnoticed: Vec<String>,
    pub mutants: u64,
    pub reached: u64,
    pub equal_value: u64,
}

pub fn javascript<'a>(arena: &'a Allocator, program: &Program<'a>) -> String {
    let mut program = program.clone_in(arena);
    let built = SemanticBuilder::new().with_enum_eval(true).build(&program);
    let scoping = built.semantic.into_scoping();
    let mut options = TransformOptions::default();
    options.typescript.only_remove_type_imports = true;
    let transformed = Transformer::new(arena, Path::new("fixture.ts"), &options)
        .build_with_scoping(scoping, &mut program);
    assert_eq!(transformed.diagnostics.into_iter().count(), 0);
    source::print(&program)
}

fn request(fixture: &Fixture<'_>) -> (Value, Vec<String>) {
    let arena = Allocator::default();
    let program = parse_as(&arena, &fixture.source, fixture.mode != Mode::Sloppy);
    let table = sites(&arena, &program);
    let references: Vec<_> = table
        .mutants
        .iter()
        .map(|mutant| {
            let reference = reference_mutant(&arena, &program, &table, mutant.id).unwrap();
            (mutant.id.0.get(), javascript(&arena, &reference))
        })
        .collect();
    let descriptions = table
        .mutants
        .iter()
        .map(|mutant| format!("{mutant:?}"))
        .collect();
    let request = json!({
        "name": fixture.name,
        "mode": fixture.mode.name(),
        "inputs": fixture.inputs,
        "original": javascript(&arena, &program),
        "mutant": javascript(&arena, &mutant_build(&arena, &program, &table)),
        "baseline": javascript(&arena, &baseline_build(&arena, &program, &table)),
        "unified": javascript(&arena, &unified_build(&arena, &program, &table)),
        "references": references,
    });
    (request, descriptions)
}

pub fn compare_builds(fixtures: &[Fixture<'_>]) -> Vec<Report> {
    compare_builds_after(fixtures, |_| {})
}

pub fn compare_builds_after(fixtures: &[Fixture<'_>], tamper: impl Fn(&mut Value)) -> Vec<Report> {
    let (mut requests, descriptions): (Vec<_>, Vec<_>) = fixtures.iter().map(request).unzip();
    requests.iter_mut().for_each(tamper);
    let chunk = requests.len().div_ceil(NODE_PROCESSES);
    let reports: Vec<Value> = thread::scope(|scope| {
        let runs: Vec<_> = requests
            .chunks(chunk)
            .map(|part| scope.spawn(|| run_node("compare_builds.mjs", part)))
            .collect();
        runs.into_iter()
            .flat_map(|run| run.join().unwrap())
            .collect()
    });
    assert_eq!(reports.len(), fixtures.len());
    reports
        .iter()
        .zip(&descriptions)
        .map(|(value, names)| report(value, names))
        .collect()
}

pub fn run_node(script: &str, requests: &[Value]) -> Vec<Value> {
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(script);
    let mut node = Command::new("node")
        .arg("--disable-warning=ExperimentalWarning")
        .arg(script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("node is installed");
    let body = serde_json::to_vec(requests).unwrap();
    node.stdin.take().unwrap().write_all(&body).unwrap();
    let output = node.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "node stopped with {}",
        output.status
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn report(value: &Value, descriptions: &[String]) -> Report {
    let count = |field: &str| value[field].as_u64().unwrap();
    let list = |field: &str| value[field].as_array().unwrap().iter();
    Report {
        name: value["name"].as_str().unwrap().into(),
        violations: list("violations")
            .map(|text| text.as_str().unwrap().into())
            .collect(),
        unnoticed: list("unnoticed")
            .map(|id| descriptions[id.as_u64().unwrap() as usize - 1].clone())
            .collect(),
        mutants: count("mutants"),
        reached: count("reached"),
        equal_value: count("equalValue"),
    }
}
