use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use tempfile::TempDir;

use crate::cli::{
    Arguments, CacheArguments, Command, CommandError, OutputFormat, RunArguments, RunCliInputs,
    resolve_run_options,
};
use crate::config::ProjectConfig;
use crate::modules::project::ProjectRoot;
use crate::report::document::ReportedStatus;
use crate::report::score::{Percent, ScoreGate, StatusCounts};
use crate::run::{EvidenceMode, LoadMutants, RunError};
use crate::workers::run_loop::LoopChoice;

struct RunOptions {
    project: Option<PathBuf>,
    diff: Option<String>,
    format: Option<OutputFormat>,
    jobs: Option<usize>,
    mutants: Option<Vec<u32>>,
    gate: ScoreGate,
}

fn parse_argv(argv: &[&str]) -> Result<RunOptions, clap::Error> {
    let parsed = Arguments::try_parse_from(argv)?;
    let RunArguments {
        project,
        diff,
        format,
        jobs,
        mutants,
        gate,
        ..
    } = match parsed.command {
        Some(Command::Run(args)) => args,
        None => parsed.run,
        _ => panic!("expected run command"),
    };
    let mutants = mutants.map(|numbers| numbers.into_iter().map(u32::from).collect());
    Ok(RunOptions {
        project,
        diff,
        format,
        jobs: jobs.map(NonZeroUsize::get),
        mutants,
        gate,
    })
}

fn parse_run(options: &[&str]) -> Result<RunOptions, clap::Error> {
    let argv: Vec<&str> = ["tsmutant", "run", "project"]
        .into_iter()
        .chain(options.iter().copied())
        .collect();
    parse_argv(&argv)
}

fn empty_cli() -> RunCliInputs {
    RunCliInputs {
        mutate: vec![],
        jobs: None,
        run_loop: None,
        load_mutants: None,
        evidence: None,
        report: None,
        format: None,
        gate: ScoreGate::default(),
        cache: CacheArguments {
            cache: None,
            no_cache: false,
        },
    }
}

#[test]
fn bare_invocation_defaults_to_run_in_current_directory() {
    let bare = parse_argv(&["tsmutant"]).unwrap();
    assert_eq!(bare.project, None);
    assert_eq!(bare.diff, None);
    assert_eq!(bare.format, None);

    let with_diff = parse_argv(&["tsmutant", "--diff", "-f", "compact", "-j", "4"]).unwrap();
    assert_eq!(with_diff.project, None);
    assert_eq!(with_diff.diff.as_deref(), Some("HEAD"));
    assert_eq!(with_diff.format, Some(OutputFormat::Compact));
    assert_eq!(with_diff.jobs, Some(4));

    let with_rev = parse_argv(&["tsmutant", "--diff", "origin/main"]).unwrap();
    assert_eq!(with_rev.diff.as_deref(), Some("origin/main"));
}

#[test]
fn without_options_a_run_prints_the_summary_of_all_mutants_and_never_fails_the_gate() {
    let run = parse_run(&[]).unwrap();
    assert_eq!(run.format, None);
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
        assert_eq!(
            parse_run(&["--format", name]).unwrap().format,
            Some(format)
        );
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

#[test]
fn report_is_only_written_when_configured_or_passed() {
    let dir = TempDir::new().unwrap();
    let project = ProjectRoot::open(dir.path()).unwrap();
    let default_run =
        resolve_run_options(&project, &ProjectConfig::default(), empty_cli()).unwrap();
    assert_eq!(default_run.report, None);

    let mut cli = empty_cli();
    cli.report = Some(PathBuf::from("out.json"));
    let with_flag = resolve_run_options(&project, &ProjectConfig::default(), cli).unwrap();
    assert_eq!(with_flag.report, Some(PathBuf::from("out.json")));
}

#[test]
fn config_values_apply_when_cli_flags_are_omitted_and_cli_overrides_them() {
    let dir = TempDir::new().unwrap();
    let project = ProjectRoot::open(dir.path()).unwrap();
    let config = ProjectConfig {
        mutate: Some(vec!["lib/**".into()]),
        jobs: NonZeroUsize::new(3),
        run_loop: Some("stock".into()),
        load_mutants: Some("ignore".into()),
        evidence: Some("reaching".into()),
        report: Some(PathBuf::from("out/report.json")),
        cache: Some(PathBuf::from("out/cache")),
        no_cache: Some(false),
        min_score: Some(85.0),
        fail_on_survivors: Some(true),
        format: Some("compact".into()),
    };
    let from_config = resolve_run_options(&project, &config, empty_cli()).unwrap();
    assert_eq!(from_config.jobs.get(), 3);
    assert_eq!(from_config.run_loop, LoopChoice::Stock);
    assert_eq!(from_config.load_mutants, LoadMutants::Ignore);
    assert_eq!(from_config.evidence, EvidenceMode::Reaching);
    assert_eq!(from_config.format, OutputFormat::Compact);
    assert_eq!(
        from_config.report,
        Some(project.path().join("out/report.json"))
    );
    assert_eq!(from_config.cache, Some(project.path().join("out/cache")));
    assert_eq!(from_config.gate.min_score, Some(Percent::new(85.0).unwrap()));
    assert!(from_config.gate.fail_on_survivors);

    let mut cli = empty_cli();
    cli.jobs = NonZeroUsize::new(1);
    cli.format = Some(OutputFormat::Github);
    cli.cache.no_cache = true;
    let overridden = resolve_run_options(&project, &config, cli).unwrap();
    assert_eq!(overridden.jobs.get(), 1);
    assert_eq!(overridden.format, OutputFormat::Github);
    assert_eq!(overridden.cache, None);
}

#[test]
fn invalid_config_values_fail_loudly() {
    let dir = TempDir::new().unwrap();
    let project = ProjectRoot::open(dir.path()).unwrap();
    let bad_format = ProjectConfig {
        format: Some("xml".into()),
        ..ProjectConfig::default()
    };
    assert!(resolve_run_options(&project, &bad_format, empty_cli()).is_err());

    let bad_score = ProjectConfig {
        min_score: Some(105.0),
        ..ProjectConfig::default()
    };
    assert!(resolve_run_options(&project, &bad_score, empty_cli()).is_err());

    let conflicting_cache = ProjectConfig {
        cache: Some(PathBuf::from("out/cache")),
        no_cache: Some(true),
        ..ProjectConfig::default()
    };
    assert!(resolve_run_options(&project, &conflicting_cache, empty_cli()).is_err());
}
