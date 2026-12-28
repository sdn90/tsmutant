pub mod settings;
pub mod suite;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::num::{NonZeroU32, NonZeroUsize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use globset::Glob;
use tempfile::TempDir;
use thiserror::Error;

use crate::baseline::coverage::{
    apply_reaching_only, collapse_costly_subsets, coverage_by_mutant, incomplete_files_by_mutant,
    load_observed_mutants,
};
use crate::baseline::relevance::RelevanceOfStockFiles;
use crate::baseline::routes::RoutedBaseline;
use crate::changes::error::ChangesError;
use crate::changes::git::changed_files;
use crate::changes::lines::ChangedFiles;
use crate::modules::build::{BuildOptions, ProjectBuild, build_project_with_options};
use crate::modules::discovery::{AutoSourceInputs, find_auto_source_files, find_source_files};
use crate::modules::error::BuildError;
use crate::modules::graph::ModuleGraph;
use crate::modules::manifest::{Manifest, ModuleId, MutantRecord};
use crate::modules::project::ProjectRoot;
use crate::mutants::id::MutantId;
use crate::report::document::Report;
use crate::report::position::SourceLines;
use crate::report::results::{MutantScope, PhaseTimes, RunResults};
use crate::report::summary::{CacheUse, Summary};
use crate::report::survivors::SurvivorReport;
use crate::run::settings::{ResolvedSuite, RoutePlan, RunSettings};
use crate::run::suite::{MeasuredSuite, SuiteInputs};
use crate::schedule::mutants::{RunTotals, run_mutants};
use crate::schedule::trace::RunTrace;
use crate::verdict::{Coverage, IncompleteFiles};
use crate::workers::error::WorkerError;
use crate::workers::pool::WorkerPool;
use crate::workers::run_loop::LoopChoice;
use crate::workers::settings::{LoadedModules, StockLoads};

#[derive(Debug, Error)]
pub enum RunError {
    #[error(transparent)]
    Build(#[from] BuildError),
    #[error(transparent)]
    Changes(#[from] ChangesError),
    #[error(transparent)]
    Worker(#[from] WorkerError),
    #[error("the instrumented source and the build do not have the same mutants")]
    DifferentMutants,
    #[error("the project has no mutant {0}")]
    UnknownMutant(NonZeroU32),
    #[error("cannot create a working directory: {0}")]
    WorkingDirectory(io::Error),
    #[error("cannot write the report {}: {error}", path.display())]
    Report { path: PathBuf, error: io::Error },
    #[error("cannot write the trace {}: {error}", path.display())]
    Trace { path: PathBuf, error: io::Error },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum LoadMutants {
    #[default]
    Run,
    Ignore,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum EvidenceMode {
    #[default]
    Whole,
    Reaching,
}

pub enum MutateTarget<'r> {
    Globs(&'r [Glob]),
    Auto,
}

pub struct RunRequest<'r> {
    pub mutate: MutateTarget<'r>,
    pub run_loop: LoopChoice,
    pub load_mutants: LoadMutants,
    pub evidence: EvidenceMode,
    pub jobs: NonZeroUsize,
    pub report: Option<&'r Path>,
    pub trace: Option<&'r Path>,
    pub cache: Option<&'r Path>,
    pub changed_since: Option<&'r str>,
    pub chosen: Option<BTreeSet<MutantId>>,
}

pub struct FinishedRun {
    measured_files: usize,
    graph: ModuleGraph,
    results: RunResults,
    times: PhaseTimes,
    totals: RunTotals,
    cache: Option<CacheUse>,
    worker_starts: u32,
}

impl FinishedRun {
    pub fn summary(&self) -> Summary<'_> {
        Summary {
            measured_files: self.measured_files,
            cache: self.cache.as_ref(),
            results: &self.results,
            times: self.times,
            totals: self.totals,
            worker_starts: self.worker_starts,
        }
    }

    pub fn survivors(&self) -> SurvivorReport<'_> {
        SurvivorReport::new(&self.results, |module| &self.graph[module].text)
    }
}

fn modules_loaded_by_vitest(loads: &StockLoads) -> Vec<PathBuf> {
    if !loads.by_spec.is_empty() {
        return loads
            .by_spec
            .values()
            .filter_map(|spec| match &spec.imports {
                LoadedModules::Modules { modules } => Some(modules),
                LoadedModules::Unknown => None,
            })
            .flatten()
            .map(|module| module.path().to_owned())
            .collect();
    }
    loads
        .by_test_file
        .values()
        .filter_map(|loaded| match loaded {
            LoadedModules::Modules { modules } => Some(modules),
            LoadedModules::Unknown => None,
        })
        .flatten()
        .map(|module| module.path().to_owned())
        .collect()
}

pub fn run_project(
    project: &ProjectRoot,
    request: &RunRequest<'_>,
) -> Result<FinishedRun, RunError> {
    let changes = request
        .changed_since
        .map(|revision| changed_files(project.path(), revision))
        .transpose()?;
    let directory = TempDir::with_prefix("tsmutant-").map_err(RunError::WorkingDirectory)?;
    let inside = |name: &str| directory.path().join(name);
    let mut times = PhaseTimes::default();

    let (settings, suite) = timed(&mut times.settings, || {
        let settings = RunSettings::below(directory.path())?;
        let suite = settings.resolve(project.path(), request.run_loop)?;
        Ok::<_, RunError>((settings, suite))
    })?;
    let ResolvedSuite {
        test_files,
        specs,
        fast_setup_files,
        coverage,
        aliases,
        plan,
        defines,
    } = suite;
    let build_directory = inside("build");
    let (sources, build) = timed(&mut times.build, || {
        let sources = match request.mutate {
            MutateTarget::Globs(globs) => {
                let found = find_source_files(project, globs, None)?;
                if specs.is_empty() {
                    found.with_test_files(test_files)?
                } else {
                    found.with_specs(specs)?
                }
            }
            MutateTarget::Auto => {
                let changed: Vec<PathBuf> = changes
                    .as_ref()
                    .map(|files| files.paths().cloned().collect())
                    .unwrap_or_default();
                let (setup_files, vitest_imports) = match &plan {
                    RoutePlan::AllInStock { loads, .. } => {
                        (&loads.setup_files, modules_loaded_by_vitest(loads))
                    }
                    RoutePlan::AllInFast | RoutePlan::ByFile { .. } => (&fast_setup_files, vec![]),
                };
                let found = find_auto_source_files(
                    project,
                    AutoSourceInputs {
                        test_files: &test_files,
                        setup_files,
                        coverage_include: coverage.include.as_deref(),
                        coverage_exclude: &coverage.exclude,
                        vitest_imports: &vitest_imports,
                        changed_files: &changed,
                        aliases: &aliases,
                    },
                )?;
                if specs.is_empty() {
                    found
                } else {
                    found.with_specs(specs)?
                }
            }
        }
        .with_setup_files(fast_setup_files)?;
        let options = BuildOptions {
            aliases: &aliases,
            defines: defines.as_ref(),
        };
        let build = build_project_with_options(project, &sources, &build_directory, &options)?;
        Ok::<_, RunError>((sources, build))
    })?;
    let in_changed_lines = changes
        .as_ref()
        .map(|files| mutants_in_changed_lines(&build, files));
    let mutants = mutants_in_scope(&build.manifest, in_changed_lines, request.chosen.as_ref())?;
    let scope = MutantScope {
        changed_since: request.changed_since.map(Into::into),
        chosen: request.chosen.clone(),
        mutants_in_all_lines: build.manifest.mutants.len(),
    };
    let outputs = [request.report, request.trace];
    let suite = SuiteInputs {
        project,
        settings: &settings,
        sources: &sources,
        build: &build,
        build_directory: &build_directory,
        instrumented_source: &inside("instrumented"),
        mutants: &mutants,
        cache: request.cache,
        outputs: outputs
            .into_iter()
            .flatten()
            .filter_map(canonical)
            .collect(),
    };
    let mut pool = WorkerPool::new(request.jobs, directory.path());
    let suite = suite.measure(plan, &mut pool, &mut times)?;
    let measured = &suite.baseline.measured;
    let mut coverage = coverage_by_mutant(mutants.iter().copied(), &suite.imports, measured);
    let ignored_load_mutants = if request.load_mutants == LoadMutants::Ignore {
        let observed = load_observed_mutants(measured);
        for mutant in observed.keys() {
            if let Some(entry) = coverage.get_mut(mutant) {
                *entry = Coverage::NotReached;
            }
        }
        observed
    } else {
        BTreeMap::new()
    };
    if request.evidence == EvidenceMode::Reaching {
        apply_reaching_only(&mut coverage);
    } else {
        collapse_costly_subsets(&mut coverage, measured);
    }
    let trace = match request.trace {
        Some(path) => RunTrace::create(path).map_err(|error| RunError::Trace {
            path: path.into(),
            error,
        })?,
        None => RunTrace::default(),
    };
    let mut finished = timed(&mut times.mutants, || {
        let relevance = RelevanceOfStockFiles::new(&build.manifest, measured, &suite.stock_files);
        run_mutants(
            &mut pool,
            &coverage,
            measured,
            &suite.stock_files,
            &relevance,
            &suite.known,
            trace,
        )
    })?;
    if let (Some(path), Some(error)) = (request.trace, finished.trace.take_error()) {
        return Err(RunError::Trace {
            path: path.into(),
            error,
        });
    }
    let cache = timed(&mut times.cache_write, || {
        request.cache.map(|_| suite.save(&finished.outcomes))
    });
    let totals = finished.totals;
    let measured_files = suite.files() - suite.reused_files;
    let MeasuredSuite {
        imports,
        baseline,
        stock_files,
        ..
    } = suite;
    let mut incomplete = incomplete_files_by_mutant(&imports, baseline.incomplete_files());
    for (mutant, files) in ignored_load_mutants {
        if let Some(existing) = incomplete.remove(&mutant) {
            let mut merged: BTreeSet<_> = existing.iter().collect();
            merged.extend(files);
            if let Some(combined) = IncompleteFiles::new(merged) {
                incomplete.insert(mutant, combined);
            }
        } else if let Some(added) = IncompleteFiles::new(files) {
            incomplete.insert(mutant, added);
        }
    }
    let ProjectBuild {
        manifest, graph, ..
    } = build;
    let baseline = RoutedBaseline::new(baseline, stock_files);
    let results = RunResults::new(scope, manifest, baseline, coverage, &incomplete, finished);
    if let Some(path) = request.report {
        write_report(&results, times, path).map_err(|error| RunError::Report {
            path: path.into(),
            error,
        })?;
    }
    Ok(FinishedRun {
        measured_files,
        graph,
        results,
        times,
        totals,
        cache,
        worker_starts: pool.starts(),
    })
}

fn mutants_in_scope(
    manifest: &Manifest,
    in_changed_lines: Option<BTreeSet<MutantId>>,
    chosen: Option<&BTreeSet<MutantId>>,
) -> Result<BTreeSet<MutantId>, RunError> {
    let all: BTreeSet<_> = manifest.mutants.iter().map(|m| MutantId(m.id)).collect();
    if let Some(unknown) = chosen.and_then(|chosen| chosen.difference(&all).next()) {
        return Err(RunError::UnknownMutant(unknown.0));
    }
    let mut mutants = in_changed_lines.unwrap_or(all);
    if let Some(chosen) = chosen {
        mutants.retain(|mutant| chosen.contains(mutant));
    }
    Ok(mutants)
}

fn mutants_in_changed_lines(build: &ProjectBuild, changes: &ChangedFiles) -> BTreeSet<MutantId> {
    let mut mutants_by_module: BTreeMap<&ModuleId, Vec<&MutantRecord>> = BTreeMap::new();
    for mutant in &build.manifest.mutants {
        mutants_by_module
            .entry(&mutant.module)
            .or_default()
            .push(mutant);
    }
    let mut changed = BTreeSet::new();
    for (module, mutants) in mutants_by_module {
        let Some(changed_lines) = changes.of_file(module.path()) else {
            continue;
        };
        let lines = SourceLines::new(&build.graph[module].text);
        changed.extend(
            mutants
                .into_iter()
                .filter(|mutant| {
                    let last_byte = mutant.end_byte.saturating_sub(1).max(mutant.start_byte);
                    let first_line = lines.line(mutant.start_byte);
                    changed_lines.intersects(&(first_line..=lines.line(last_byte)))
                })
                .map(|mutant| MutantId(mutant.id)),
        );
    }
    changed
}

fn canonical(output: &Path) -> Option<PathBuf> {
    let output = std::path::absolute(output).ok()?;
    let directory = fs::canonicalize(output.parent()?).ok()?;
    Some(directory.join(output.file_name()?))
}

fn timed<T>(phase: &mut Duration, work: impl FnOnce() -> T) -> T {
    let started = Instant::now();
    let result = work();
    *phase += started.elapsed();
    result
}

fn write_report(results: &RunResults, times: PhaseTimes, path: &Path) -> io::Result<()> {
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    let mut file = BufWriter::new(File::create(path)?);
    serde_json::to_writer(&mut file, &Report::new(results, times)?)?;
    file.flush()
}
