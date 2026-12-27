use std::io::{self, Write};
use std::num::{NonZeroU32, NonZeroU64, NonZeroUsize};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread::{self, available_parallelism};
use std::time::Duration;

use clap::{Args, Parser, Subcommand, ValueEnum};
use globset::{Glob, GlobBuilder};

use crate::config::{ConfigError, ProjectConfig};
use crate::differential::command::compare_reports;
use crate::differential::error::DifferentialError;
use crate::differential::print::Comparison;
use crate::modules::build::build_project;
use crate::modules::discovery::{SourceFiles, find_source_files};
use crate::modules::error::BuildError;
use crate::modules::instrumented_source::write_instrumented_source;
use crate::modules::numbering::list_mutants;
use crate::modules::project::ProjectRoot;
use crate::mutants::id::MutantId;
use crate::oracle::error::OracleError;
use crate::oracle::interrupt::Interrupt;
use crate::oracle::report::OracleReport;
use crate::oracle::request::{MutantSelection, OracleRequest};
use crate::oracle::run::run_oracle;
use crate::report::compact::Compact;
use crate::report::github::{AnnotationLevel, GithubAnnotations, path_in_repository};
use crate::report::markdown::Markdown;
use crate::report::score::{GateFailure, Percent, ScoreGate};
use crate::report::survivors::SurvivorReport;
use crate::run::{EvidenceMode, LoadMutants, RunError, RunRequest, run_project};
use crate::workers::run_loop::LoopChoice;
use crate::workers::settings::read_test_files;

#[cfg(test)]
mod tests;

const DEFAULT_CACHE: &str = "node_modules/.cache/tsmutant";
const DEFAULT_MUTATE: &str = "src/**";
const DEFAULT_REPORT: &str = "mutation-report.json";
const GATE_FAILURE_EXIT_CODE: u8 = 2;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
enum OutputFormat {
    #[default]
    Summary,
    Compact,
    Json,
    Markdown,
    Github,
}

#[derive(Parser)]
#[command(version, about = "Mutation tester for TypeScript")]
struct Arguments {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    #[command(about = "Write all project modules, with all mutants, to a build directory")]
    Build(BuildArguments),
    #[command(
        about = "Write the instrumented source of each project module, for the Vite pipeline of the project"
    )]
    Instrument(BuildArguments),
    #[command(about = "Test each mutant of the project and write a report")]
    Run {
        #[arg(help = "Project directory")]
        project: PathBuf,
        #[arg(
            long,
            value_name = "GLOB",
            value_parser = parse_glob,
            help = "Source files to mutate, relative to the project. Defaults to src/**. Can repeat"
        )]
        mutate: Vec<Glob>,
        #[arg(
            long,
            value_name = "N",
            help = "Number of lanes that do processor work. Default: the number of cores. Up to 2 more for each one run the tests that mostly sleep"
        )]
        jobs: Option<NonZeroUsize>,
        #[arg(long, value_enum, help = "What runs the test files")]
        run_loop: Option<LoopChoice>,
        #[arg(
            long,
            value_enum,
            help = "Whether to run or ignore mutants observed during module load and setup"
        )]
        load_mutants: Option<LoadMutants>,
        #[arg(
            long,
            value_enum,
            help = "Whole runs the full file after covering tests pass; reaching runs only reaching tests"
        )]
        evidence: Option<EvidenceMode>,
        #[arg(
            long,
            value_name = "FILE",
            help = "Report file, in the mutation-testing-report-schema format. Defaults to mutation-report.json"
        )]
        report: Option<PathBuf>,
        #[arg(
            long,
            value_name = "FILE",
            help = "Also write the time and the end of each evidence run, one JSON object on each line"
        )]
        trace: Option<PathBuf>,
        #[arg(
            long,
            value_name = "REVISION",
            help = "Test only the mutants in lines that differ from this git revision, new files included"
        )]
        diff: Option<String>,
        #[arg(
            long,
            value_name = "NUMBERS",
            value_delimiter = ',',
            help = "Test only the mutants with these numbers. With --diff, only those of them in the changed lines"
        )]
        mutants: Option<Vec<NonZeroU32>>,
        #[arg(
            long,
            value_enum,
            help = "What to print. Each format except summary shows the mutants that no test detects"
        )]
        format: Option<OutputFormat>,
        #[command(flatten)]
        gate: ScoreGate,
        #[command(flatten)]
        cache: CacheArguments,
    },
    #[command(about = "Print the mutant list as JSON")]
    Mutants {
        #[command(flatten)]
        selection: Selection,
    },
    #[command(about = "Test each mutant as plain source text with stock vitest")]
    Oracle(OracleArguments),
    #[command(about = "Check the verdicts of a run against reports of the oracle")]
    Compare(CompareArguments),
}

#[derive(Args)]
struct BuildArguments {
    #[command(flatten)]
    selection: Selection,
    #[arg(
        long,
        value_name = "DIR",
        help = "Build directory to create or replace"
    )]
    out: PathBuf,
    #[arg(
        long,
        value_name = "FILE",
        help = "Settings of the project, with its test files. Without it, the test files follow the default pattern of vitest"
    )]
    settings: Option<PathBuf>,
}

struct BuildRequest {
    root: ProjectRoot,
    files: SourceFiles,
    out: PathBuf,
}

impl BuildArguments {
    fn request(&self) -> Result<BuildRequest, CommandError> {
        let out =
            std::path::absolute(&self.out).map_err(|error| BuildError::file(&self.out, error))?;
        let (root, mut files) = self.selection.find(Some(&out))?;
        if let Some(settings) = &self.settings {
            files = files.with_test_files(read_test_files(settings).map_err(RunError::from)?)?;
        }
        Ok(BuildRequest { root, files, out })
    }
}

#[derive(Args)]
struct CacheArguments {
    #[arg(
        long,
        value_name = "DIR",
        help = "Directory for results that a later run can reuse. Default: node_modules/.cache/tsmutant in the project"
    )]
    cache: Option<PathBuf>,
    #[arg(
        long,
        conflicts_with = "cache",
        help = "Run each test again, and do not keep the results"
    )]
    no_cache: bool,
}

impl CacheArguments {
    fn directory(
        self,
        project: &ProjectRoot,
        config_cache: Option<&Path>,
        config_no_cache: Option<bool>,
    ) -> Result<Option<PathBuf>, CommandError> {
        if self.no_cache {
            return Ok(None);
        }
        if let Some(directory) = self.cache {
            return std::path::absolute(&directory)
                .map(Some)
                .map_err(|error| BuildError::file(&directory, error).into());
        }
        if config_no_cache == Some(true) && config_cache.is_some() {
            return Err(CommandError::ConfigValue(
                "config sets both cache and noCache".into(),
            ));
        }
        if config_no_cache == Some(true) {
            return Ok(None);
        }
        if let Some(directory) = config_cache {
            let resolved = project.path().join(directory);
            return std::path::absolute(&resolved)
                .map(Some)
                .map_err(|error| BuildError::file(&resolved, error).into());
        }
        Ok(Some(project.path().join(DEFAULT_CACHE)))
    }
}

#[derive(Args)]
struct CompareArguments {
    #[command(flatten)]
    selection: Selection,
    #[arg(long, value_name = "FILE", help = "Report of tsmutant run")]
    run: PathBuf,
    #[arg(
        long,
        value_name = "FILE",
        required = true,
        help = "Report of tsmutant oracle. Can repeat. The last report of a mutant counts"
    )]
    oracle: Vec<PathBuf>,
    #[command(flatten)]
    limits: OracleLimits,
}

#[derive(Args)]
struct OracleLimits {
    #[arg(
        long,
        value_name = "COUNT",
        help = "Mutants to test at the same time. They share the cores. The default is half of the cores"
    )]
    jobs: Option<NonZeroUsize>,
    #[arg(
        long,
        value_name = "SECONDS",
        default_value = "60",
        help = "Time without progress in a test file after which vitest is stopped"
    )]
    limit: NonZeroU64,
}

impl OracleLimits {
    fn request(&self, mutate: &[Glob], selection: MutantSelection) -> OracleRequest {
        OracleRequest {
            mutate: mutate.into(),
            selection,
            jobs: self.jobs.unwrap_or_else(half_of_the_cores),
            limit: Duration::from_secs(self.limit.get()),
        }
    }
}

#[derive(Args)]
struct OracleArguments {
    #[command(flatten)]
    selection: Selection,
    #[arg(
        long,
        value_name = "FILE",
        help = "Report to write, in JSON Lines format: the run, then one line for each finished mutant"
    )]
    out: PathBuf,
    #[command(flatten)]
    mutants: MutantArguments,
    #[arg(
        long,
        value_name = "SEED",
        default_value_t = 0,
        help = "Seed of --sample"
    )]
    seed: u64,
    #[command(flatten)]
    limits: OracleLimits,
}

#[derive(Args)]
#[group(required = true, multiple = false)]
struct MutantArguments {
    #[arg(long, help = "Test all mutants")]
    all: bool,
    #[arg(
        long,
        value_name = "NUMBERS",
        value_delimiter = ',',
        help = "Test the mutants with these numbers"
    )]
    mutants: Vec<NonZeroU32>,
    #[arg(long, value_name = "COUNT", help = "Test a random sample of mutants")]
    sample: Option<NonZeroUsize>,
    #[arg(
        long,
        value_name = "FILE",
        help = "Run only named tests: JSON list of { mutant, testFile, tests }"
    )]
    named_tests: Option<PathBuf>,
}

impl OracleArguments {
    fn request(&self) -> Result<OracleRequest, OracleError> {
        let mutants = &self.mutants;
        let selection = if let Some(path) = &mutants.named_tests {
            MutantSelection::read_named_tests(path)?
        } else if let Some(size) = mutants.sample {
            MutantSelection::Sample {
                size: size.get(),
                seed: self.seed,
            }
        } else if mutants.all {
            MutantSelection::All
        } else {
            MutantSelection::Numbers(mutants.mutants.iter().copied().collect())
        };
        Ok(self.limits.request(&self.selection.mutate, selection))
    }
}

fn half_of_the_cores() -> NonZeroUsize {
    let cores = thread::available_parallelism().map_or(1, NonZeroUsize::get);
    NonZeroUsize::new(cores / 2).unwrap_or(NonZeroUsize::MIN)
}

#[derive(Args)]
struct Selection {
    #[arg(help = "Project directory")]
    project: PathBuf,
    #[arg(
        long,
        value_name = "GLOB",
        value_parser = parse_glob,
        default_value = "src/**",
        help = "Source files to mutate, relative to the project. Can repeat"
    )]
    mutate: Vec<Glob>,
}

impl Selection {
    fn find(&self, out: Option<&Path>) -> Result<(ProjectRoot, SourceFiles), BuildError> {
        let root = ProjectRoot::open(&self.project)?;
        let files = find_source_files(&root, &self.mutate, out)?;
        Ok((root, files))
    }
}

fn parse_glob(text: &str) -> Result<Glob, globset::Error> {
    GlobBuilder::new(text).literal_separator(true).build()
}

pub fn run() -> ExitCode {
    match execute(Arguments::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            error.exit_code()
        }
    }
}

fn execute(command: Command) -> Result<(), CommandError> {
    let mut stdout = io::stdout().lock();
    match command {
        Command::Build(arguments) => {
            let BuildRequest { root, files, out } = arguments.request()?;
            let manifest = build_project(&root, &files, &out)?.manifest;
            writeln!(
                stdout,
                "{} modules, {} test files, {} mutants in {}",
                manifest.modules.len(),
                manifest.test_files.len(),
                manifest.mutants.len(),
                out.display()
            )
        }
        Command::Instrument(arguments) => {
            let BuildRequest { root, files, out } = arguments.request()?;
            let instrumented = write_instrumented_source(&root, &files, &out)?;
            writeln!(
                stdout,
                "{} modules, {} modules that do not parse, {} mutants in {}",
                instrumented.modules.len(),
                instrumented.unparsed_modules.len(),
                instrumented.mutants.len(),
                out.display()
            )
        }
        Command::Run {
            project,
            mutate,
            jobs,
            run_loop,
            load_mutants,
            evidence,
            report,
            trace,
            diff,
            mutants,
            format,
            gate,
            cache,
        } => {
            let project = ProjectRoot::open(&project)?;
            let config = ProjectConfig::load(project.path())?;
            let resolved = resolve_run_options(
                &project,
                &config,
                RunCliInputs {
                    mutate,
                    jobs,
                    run_loop,
                    load_mutants,
                    evidence,
                    report,
                    format,
                    gate,
                    cache,
                },
            )?;
            let request = RunRequest {
                mutate: &resolved.mutate,
                run_loop: resolved.run_loop,
                load_mutants: resolved.load_mutants,
                evidence: resolved.evidence,
                jobs: resolved.jobs,
                report: &resolved.report,
                trace: trace.as_deref(),
                cache: resolved.cache.as_deref(),
                changed_since: diff.as_deref(),
                chosen: mutants.map(|numbers| numbers.into_iter().map(MutantId).collect()),
            };
            let finished = run_project(&project, &request)?;
            let survivors = finished.survivors();
            let passed = resolved.gate.check(&survivors.counts);
            match resolved.format {
                OutputFormat::Summary => {
                    writeln!(
                        stdout,
                        "{}report: {}",
                        finished.summary(),
                        resolved.report.display()
                    )
                }
                OutputFormat::Compact => write!(stdout, "{}", Compact(&survivors)),
                OutputFormat::Json => write_json(&mut stdout, &survivors),
                OutputFormat::Markdown => write!(stdout, "{}", Markdown(&survivors)),
                OutputFormat::Github => {
                    let annotations = GithubAnnotations {
                        report: &survivors,
                        level: match passed {
                            Ok(()) => AnnotationLevel::Warning,
                            Err(_) => AnnotationLevel::Error,
                        },
                        project_in_repository: path_in_repository(project.path()),
                    };
                    write!(stdout, "{annotations}")
                }
            }
            .map_err(CommandError::Output)?;
            return passed.map_err(CommandError::Gate);
        }
        Command::Mutants { selection } => {
            let (_, files) = selection.find(None)?;
            let mutants = list_mutants(&files)?;
            serde_json::to_writer_pretty(&mut stdout, &mutants)
                .map_err(io::Error::from)
                .and_then(|()| writeln!(stdout))
        }
        Command::Oracle(arguments) => {
            let report = write_oracle_report(&arguments)?;
            writeln!(stdout, "{}", report.summary())
        }
        Command::Compare(arguments) => {
            write!(stdout, "{}", compare_with_oracle(&arguments)?)
        }
    }
    .map_err(CommandError::Output)
}

#[derive(Debug, thiserror::Error)]
enum CommandError {
    #[error(transparent)]
    Build(#[from] BuildError),
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error("config: {0}")]
    ConfigValue(String),
    #[error(transparent)]
    Run(#[from] RunError),
    #[error(transparent)]
    Oracle(#[from] OracleError),
    #[error(transparent)]
    Differential(#[from] DifferentialError),
    #[error("standard output: {0}")]
    Output(io::Error),
    #[error(transparent)]
    Gate(GateFailure),
}

struct RunCliInputs {
    mutate: Vec<Glob>,
    jobs: Option<NonZeroUsize>,
    run_loop: Option<LoopChoice>,
    load_mutants: Option<LoadMutants>,
    evidence: Option<EvidenceMode>,
    report: Option<PathBuf>,
    format: Option<OutputFormat>,
    gate: ScoreGate,
    cache: CacheArguments,
}

struct ResolvedRun {
    mutate: Vec<Glob>,
    jobs: NonZeroUsize,
    run_loop: LoopChoice,
    load_mutants: LoadMutants,
    evidence: EvidenceMode,
    report: PathBuf,
    format: OutputFormat,
    gate: ScoreGate,
    cache: Option<PathBuf>,
}

fn parse_config_enum<T: ValueEnum>(field: &str, value: &str) -> Result<T, CommandError> {
    T::from_str(value, true)
        .map_err(|_| CommandError::ConfigValue(format!("invalid {field}: {value}")))
}

fn resolve_run_options(
    project: &ProjectRoot,
    config: &ProjectConfig,
    cli: RunCliInputs,
) -> Result<ResolvedRun, CommandError> {
    let mutate = if !cli.mutate.is_empty() {
        cli.mutate
    } else if let Some(patterns) = &config.mutate {
        patterns
            .iter()
            .map(|pattern| {
                parse_glob(pattern).map_err(|error| {
                    CommandError::ConfigValue(format!("invalid mutate glob {pattern}: {error}"))
                })
            })
            .collect::<Result<Vec<_>, _>>()?
    } else {
        vec![parse_glob(DEFAULT_MUTATE).expect("default glob is valid")]
    };
    let jobs = cli
        .jobs
        .or(config.jobs)
        .or_else(|| available_parallelism().ok())
        .unwrap_or(NonZeroUsize::MIN);
    let run_loop = match (cli.run_loop, config.run_loop.as_deref()) {
        (Some(value), _) => value,
        (None, Some(value)) => parse_config_enum("runLoop", value)?,
        (None, None) => LoopChoice::Auto,
    };
    let load_mutants = match (cli.load_mutants, config.load_mutants.as_deref()) {
        (Some(value), _) => value,
        (None, Some(value)) => parse_config_enum("loadMutants", value)?,
        (None, None) => LoadMutants::Run,
    };
    let evidence = match (cli.evidence, config.evidence.as_deref()) {
        (Some(value), _) => value,
        (None, Some(value)) => parse_config_enum("evidence", value)?,
        (None, None) => EvidenceMode::Whole,
    };
    let format = match (cli.format, config.format.as_deref()) {
        (Some(value), _) => value,
        (None, Some(value)) => parse_config_enum("format", value)?,
        (None, None) => OutputFormat::Summary,
    };
    let report = match (cli.report, config.report.as_deref()) {
        (Some(path), _) => path,
        (None, Some(path)) => project.path().join(path),
        (None, None) => PathBuf::from(DEFAULT_REPORT),
    };
    let min_score = match (cli.gate.min_score, config.min_score) {
        (Some(value), _) => Some(value),
        (None, Some(value)) => Some(
            Percent::new(value)
                .map_err(|error| CommandError::ConfigValue(format!("invalid minScore: {error}")))?,
        ),
        (None, None) => None,
    };
    let gate = ScoreGate {
        min_score,
        fail_on_survivors: cli.gate.fail_on_survivors || config.fail_on_survivors.unwrap_or(false),
    };
    let cache = cli
        .cache
        .directory(project, config.cache.as_deref(), config.no_cache)?;
    Ok(ResolvedRun {
        mutate,
        jobs,
        run_loop,
        load_mutants,
        evidence,
        report,
        format,
        gate,
        cache,
    })
}

impl CommandError {
    fn exit_code(&self) -> ExitCode {
        match self {
            Self::Gate(_) => ExitCode::from(GATE_FAILURE_EXIT_CODE),
            _ => ExitCode::FAILURE,
        }
    }
}

fn write_json(out: &mut impl Write, survivors: &SurvivorReport<'_>) -> io::Result<()> {
    serde_json::to_writer(&mut *out, survivors)?;
    writeln!(out)
}

fn write_oracle_report(arguments: &OracleArguments) -> Result<OracleReport, OracleError> {
    let out = std::path::absolute(&arguments.out)
        .map_err(|error| OracleError::file(&arguments.out, error))?;
    if let Some(directory) = out.parent().filter(|directory| !directory.is_dir()) {
        return Err(BuildError::NotADirectory(directory.into()).into());
    }
    let request = arguments.request()?;
    let root = ProjectRoot::open(&arguments.selection.project)?;
    run_oracle(&root, &request, &interrupt_on_signals()?, Some(&out))
}

fn interrupt_on_signals() -> Result<Interrupt, OracleError> {
    Interrupt::on_signals().map_err(|error| OracleError::file(Path::new("signal handler"), error))
}

fn compare_with_oracle(arguments: &CompareArguments) -> Result<Comparison, DifferentialError> {
    let Selection { project, mutate } = &arguments.selection;
    let root = ProjectRoot::open(project).map_err(OracleError::from)?;
    compare_reports(root.path(), &arguments.run, &arguments.oracle, |requests| {
        let selection = MutantSelection::NamedTests(requests);
        let request = arguments.limits.request(mutate, selection);
        run_oracle(&root, &request, &interrupt_on_signals()?, None)
    })
}
