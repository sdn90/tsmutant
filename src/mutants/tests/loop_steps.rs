use std::io::{Write, stderr};

use oxc::allocator::Allocator;
use serde_json::{Value, json};

use crate::mutants::instrument::{baseline_build, mutant_build};
use crate::mutants::reference::reference_mutant;
use crate::mutants::steps::count_loop_steps;
use crate::mutants::tests::loop_cases::EACH_ITERATION_LOGS_ONCE;
use crate::mutants::tests::node::{Mode, javascript, run_node};
use crate::mutants::tests::sources::{parse_as, sites};

const HIGH_BUDGET: u64 = 200;

#[derive(Debug, PartialEq)]
struct Observation {
    events: Vec<Value>,
    events_at_first_stop: Option<u64>,
    stopped_at: Vec<u64>,
    steps: u64,
    end: Value,
}

impl Observation {
    fn plain(&self) -> (&[Value], &Value) {
        (&self.events, &self.end)
    }
}

struct Builds {
    original: String,
    mutant: String,
    baseline: String,
    counted_references: Vec<(u32, String, String)>,
}

fn builds(mode: Mode, source: &str) -> Builds {
    let arena = Allocator::default();
    let program = parse_as(&arena, source, mode != Mode::Sloppy);
    let table = sites(&arena, &program);
    let counted_references = table
        .mutants
        .iter()
        .map(|mutant| {
            let mut reference = reference_mutant(&arena, &program, &table, mutant.id).unwrap();
            count_loop_steps(&arena, &mut reference);
            let description = format!("{mutant:?}");
            (
                mutant.id.0.get(),
                description,
                javascript(&arena, &reference),
            )
        })
        .collect();
    Builds {
        original: javascript(&arena, &program),
        mutant: javascript(&arena, &mutant_build(&arena, &program, &table)),
        baseline: javascript(&arena, &baseline_build(&arena, &program, &table)),
        counted_references,
    }
}

fn run(mode: Mode, code: &str, active: u32, budget: u64) -> Value {
    json!({ "mode": mode.name(), "code": code, "active": active, "budget": budget })
}

fn observe(runs: &[Value]) -> Vec<Observation> {
    let numbers = |value: &Value| {
        let list = value.as_array().unwrap().iter();
        list.map(|number| number.as_u64().unwrap()).collect()
    };
    let observations: Vec<_> = run_node("observe_steps.mjs", runs)
        .iter()
        .map(|value| Observation {
            events: value["events"].as_array().unwrap().clone(),
            events_at_first_stop: value["eventsAtFirstStop"].as_u64(),
            stopped_at: numbers(&value["stoppedAt"]),
            steps: value["steps"].as_u64().unwrap(),
            end: value["end"].clone(),
        })
        .collect();
    assert_eq!(observations.len(), runs.len());
    observations
}

fn steps_above(budget: u64, steps: u64) -> Vec<u64> {
    (budget + 1..=steps).collect()
}

#[test]
fn each_iteration_counts_one_step_and_changes_nothing_else() {
    for &(name, mode, source) in EACH_ITERATION_LOGS_ONCE {
        let builds = builds(mode, source);
        let observed = observe(&[
            run(mode, &builds.original, 0, HIGH_BUDGET),
            run(mode, &builds.mutant, 0, HIGH_BUDGET),
            run(mode, &builds.baseline, 0, HIGH_BUDGET),
        ]);
        let original = &observed[0];
        assert_eq!(original.steps, 0, "{name}");
        assert_eq!(observed[1].steps, observed[2].steps, "{name}");
        for build in &observed[1..] {
            assert_eq!(build.plain(), original.plain(), "{name}");
            assert!(build.steps >= original.events.len() as u64, "{name}");
            assert!(build.stopped_at.is_empty(), "{name}");
        }
    }
}

#[test]
fn a_low_budget_stops_at_the_first_iteration_above_it() {
    for &(name, mode, source) in EACH_ITERATION_LOGS_ONCE {
        let builds = builds(mode, source);
        let observed_full = observe(&[
            run(mode, &builds.original, 0, HIGH_BUDGET),
            run(mode, &builds.mutant, 0, HIGH_BUDGET),
        ]);
        let original = &observed_full[0];
        let total_steps = observed_full[1].steps;
        let runs: Vec<_> = (0..total_steps)
            .flat_map(|budget| {
                [&builds.mutant, &builds.baseline].map(|code| run(mode, code, 0, budget))
            })
            .collect();
        for (index, stopped) in observe(&runs).iter().enumerate() {
            let budget = index as u64 / 2;
            let first_stop = stopped
                .events_at_first_stop
                .unwrap_or_else(|| panic!("{name}, budget {budget}: did not stop"))
                as usize;
            assert!(first_stop as u64 <= budget, "{name}, budget {budget}");
            assert_eq!(
                stopped.events[..first_stop],
                original.events[..first_stop],
                "{name}, budget {budget}"
            );
            assert_eq!(
                stopped.stopped_at,
                steps_above(budget, stopped.steps),
                "{name}, budget {budget}"
            );
        }
    }
}

#[test]
fn each_mutant_counts_the_steps_of_its_reference() {
    let (mut mutants, mut endless) = (0, 0);
    for &(name, mode, source) in EACH_ITERATION_LOGS_ONCE {
        let builds = builds(mode, source);
        let runs: Vec<_> = builds
            .counted_references
            .iter()
            .flat_map(|(id, _, reference)| {
                [
                    run(mode, reference, 0, HIGH_BUDGET),
                    run(mode, &builds.mutant, *id, HIGH_BUDGET),
                ]
            })
            .collect();
        let observed = observe(&runs);
        for ((_, description, _), pair) in builds.counted_references.iter().zip(observed.chunks(2))
        {
            assert_eq!(pair[1], pair[0], "{name}, {description}");
            mutants += 1;
            endless += u32::from(!pair[1].stopped_at.is_empty());
        }
    }
    let _ = writeln!(
        stderr(),
        "loop steps: {mutants} mutants, {endless} stopped by the budget"
    );
}

#[test]
fn an_endless_mutant_ends_by_its_budget() {
    let endless = [
        ("for (let i = 0; i < 3; i++) log(i)", "UpdateOperator"),
        ("let n = 0; while (n < 3) { n++ }", "BlockStatement"),
        ("let n = 0; while (n < 3) n += 1", "AssignmentOperator"),
        (
            "let n = 0; do { log(n) } while (++n !== 3)",
            "UpdateOperator",
        ),
        (
            "let n = 0; for (;;) { if (++n > 3) break }",
            "ConditionalExpression",
        ),
        (
            "const f = async () => { let n = 0; while (n < 3) { await null; n++ } }; await f()",
            "UpdateOperator",
        ),
        (
            "log([3].map((n) => { while (n > 0) n--; return n }).slice(0))",
            "UpdateOperator",
        ),
        (
            "const f = (n) => (n === 0 ? 0 : f(n - 1)); log(f(3))",
            "ArithmeticOperator",
        ),
        (
            "let left = 3; const next = () => ({ value: 0, done: left-- === 0 }); log(Array.from({ [Symbol.iterator]: () => ({ next }) }).length)",
            "UpdateOperator",
        ),
    ];
    for (source, mutator) in endless {
        let builds = builds(Mode::Strict, source);
        let runs: Vec<_> = builds
            .counted_references
            .iter()
            .filter(|(_, description, _)| description.contains(mutator))
            .map(|&(id, ..)| run(Mode::Strict, &builds.mutant, id, HIGH_BUDGET))
            .collect();
        let stopped = observe(&runs).into_iter().any(|run| {
            run.stopped_at == [HIGH_BUDGET + 1]
                && run.end["outcome"] == "OverBudget: more than 200 loop steps"
        });
        assert!(stopped, "{source}");
    }
}

#[test]
fn a_catch_in_user_code_hides_one_error_but_not_the_next_step() {
    let caught_in_an_outer_loop = "for (const k of [1, 2]) { log('outer'); try { for (;;) log('inner') } catch (e) { input.push(e.name) } }";
    let caught_outside_each_loop = "[1, 2, 3].forEach(() => { try { for (;;) log('inner') } catch (e) { input.push(e.name) } })";
    let caught_in_the_same_loop =
        "for (;;) { try { log('body') } catch (e) { input.push(e.name) } }";
    let cases = [
        (
            caught_in_an_outer_loop,
            vec![6, 7],
            5,
            "OverBudget: more than 5 loop steps",
        ),
        (
            caught_outside_each_loop,
            vec![6, 7],
            4,
            "OverBudget: more than 5 loop steps",
        ),
        (
            caught_in_the_same_loop,
            vec![6],
            5,
            "OverBudget: more than 5 loop steps",
        ),
    ];
    for (source, stopped_at, expected_events, end) in cases {
        let builds = builds(Mode::Strict, source);
        let runs = [&builds.mutant, &builds.baseline].map(|code| run(Mode::Strict, code, 0, 5));
        for observed in observe(&runs) {
            assert_eq!(observed.stopped_at, stopped_at, "{source}");
            assert_eq!(observed.events.len(), expected_events, "{source}");
            assert_eq!(observed.end["outcome"], end, "{source}");
        }
    }
}
