use std::process::ExitCode;

use clap::Parser;

use crate::cli::{Arguments, Command, CommandError, OutputFormat};
use crate::report::document::ReportedStatus;
use crate::report::score::{ScoreGate, StatusCounts};
use crate::run::RunError;

struct RunOptions {
    format: OutputFormat,
    mutants: Option<Vec<u32>>,
    gate: ScoreGate,
}

fn parse_run(options: &[&str]) -> Result<RunOptions, clap::Error> {
    let arguments = ["tsmutant", "run", "project"].iter().chain(options);
    let Command::Run {
        format,
        mutants,
        gate,
        ..
    } = Arguments::try_parse_from(arguments)?.command
    else {
        panic!("the command is run");
    };
    let mutants = mutants.map(|numbers| numbers.into_iter().map(u32::from).collect());
    Ok(RunOptions {
        format,
        mutants,
        gate,
    })
}

#[test]
fn without_options_a_run_prints_the_summary_of_all_mutants_and_never_fails_the_gate() {
    let run = parse_run(&[]).unwrap();
    assert_eq!(run.format, OutputFormat::Summary);
    assert_eq!(run.mutants, None);
    let all_survive = StatusCounts::from_iter([ReportedStatus::Survived]);
    assert_eq!(run.gate.check(&all_survive), Ok(()));
}

#[test]
fn each_format_has_a_name() {
    for (name, format) in [
        ("summary", OutputFormat::Summary),
        ("compact", OutputFormat::Compact),
        ("json", OutputFormat::Json),
        ("markdown", OutputFormat::Markdown),
        ("github", OutputFormat::Github),
    ] {
        assert_eq!(parse_run(&["--format", name]).unwrap().format, format);
    }
    assert!(parse_run(&["--format", "xml"]).is_err());
}

#[test]
fn a_minimum_score_is_a_number_from_0_to_100() {
    for valid in ["0", "79.5", "100"] {
        assert!(parse_run(&["--min-score", valid]).is_ok(), "{valid}");
    }
    for invalid in ["-0.1", "100.1", "NaN", "inf", "80%", ""] {
        let option = format!("--min-score={invalid}");
        assert!(parse_run(&[&option]).is_err(), "{invalid}");
    }
}

#[test]
fn mutant_numbers_are_separated_by_commas_and_start_at_1() {
    let run = parse_run(&["--mutants", "7,12", "--diff", "main"]).unwrap();
    assert_eq!(run.mutants, Some(vec![7, 12]));
    for invalid in ["0", "7,", "x", ""] {
        assert!(parse_run(&["--mutants", invalid]).is_err(), "{invalid}");
    }
}

#[test]
fn a_failed_gate_has_its_own_exit_code() {
    let gate = parse_run(&["--fail-on-survivors"]).unwrap().gate;
    let counts = StatusCounts::from_iter([ReportedStatus::Survived]);
    let failure = CommandError::Gate(gate.check(&counts).unwrap_err());
    assert_eq!(failure.exit_code(), ExitCode::from(2));
    let other = CommandError::Run(RunError::DifferentMutants);
    assert_eq!(other.exit_code(), ExitCode::from(1));
}
