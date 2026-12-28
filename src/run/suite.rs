use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::baseline::file::Baseline;
use crate::baseline::imports::{
    MutantsInImports, files_with_unnamed_imports, mutants_in_imports, mutants_in_loaded_modules,
};
use crate::baseline::measure::measure_baseline;
use crate::baseline::routes::{StockFiles, StockReason};
use crate::cache::outcomes::RunOutcomes;
use crate::cache::refusal::Refusal;
use crate::cache::session::{KnownResults, ResultCache, SavedResults};
use crate::modules::build::ProjectBuild;
use crate::modules::discovery::SourceFiles;
use crate::modules::instrumented_source::write_instrumented_source;
use crate::modules::manifest::MutantRange;
use crate::modules::project::ProjectRoot;
use crate::mutants::id::MutantId;
use crate::report::results::PhaseTimes;
use crate::report::summary::CacheUse;
use crate::run::settings::{RoutePlan, RunSettings};
use crate::run::{RunError, timed};
use crate::suite::file::TestFileId;
use crate::workers::pool::WorkerPool;
use crate::workers::process::{WorkerKind, WorkerLaunch};
use crate::workers::run_loop::RunLoop;
use crate::workers::settings::StockLoads;

pub struct SuiteInputs<'r> {
    pub project: &'r ProjectRoot,
    pub settings: &'r RunSettings,
    pub sources: &'r SourceFiles,
    pub build: &'r ProjectBuild,
    pub build_directory: &'r Path,
    pub instrumented_source: &'r Path,
    pub mutants: &'r BTreeSet<MutantId>,
    pub cache: Option<&'r Path>,
    pub outputs: Vec<PathBuf>,
}

#[derive(Default)]
struct MeasuredLoop<'r> {
    cache: Option<ResultCache<'r>>,
    reused_files: BTreeSet<TestFileId>,
    baseline: Baseline,
    known: RunOutcomes,
}

pub struct MeasuredSuite<'r> {
    pub imports: MutantsInImports,
    pub baseline: Baseline,
    pub stock_files: StockFiles,
    pub known: RunOutcomes,
    pub reused_files: usize,
    refused_by_fast: Baseline,
    fast_cache: Option<ResultCache<'r>>,
    stock_cache: Option<ResultCache<'r>>,
}

struct FastSuite {
    imports: MutantsInImports,
    files: BTreeSet<TestFileId>,
    refused: StockFiles,
}

impl<'r> SuiteInputs<'r> {
    pub fn measure(
        &self,
        plan: RoutePlan,
        pool: &mut WorkerPool,
        times: &mut PhaseTimes,
    ) -> Result<MeasuredSuite<'r>, RunError> {
        let (fast, mut imports, mut stock_files, loads) = match plan {
            RoutePlan::AllInFast => {
                let suite = self.fast_suite(None);
                let fast = self.measure_in_fast(&suite.files, pool, times)?;
                (fast, suite.imports, StockFiles::default(), None)
            }
            RoutePlan::ByFile { refusals } => {
                let suite = self.fast_suite(Some(&refusals));
                let fast = self.measure_in_fast(&suite.files, pool, times)?;
                let mut stock_files = suite.refused;
                stock_files.add_files_that_fast_loop_refused(&fast.baseline);
                let loads = timed(&mut times.settings, || self.loads_of(&stock_files))?;
                (fast, suite.imports, stock_files, loads)
            }
            RoutePlan::AllInStock { loads, reason } => {
                let files = self.build.manifest.test_files.iter();
                let files = files.map(|file| (TestFileId(file.id), reason.clone()));
                let imports = MutantsInImports::new();
                (
                    MeasuredLoop::default(),
                    imports,
                    files.collect(),
                    Some(loads),
                )
            }
        };
        let MeasuredLoop {
            cache: fast_cache,
            reused_files: mut reused_in_fast,
            baseline: mut fast_baseline,
            known,
        } = fast;
        let refused_by_fast = fast_baseline.take_files(|file| stock_files.has(file));
        reused_in_fast.retain(|&file| !stock_files.has(file));
        imports.retain(|&file, _| !stock_files.has(file));
        if let Some(loads) = &loads {
            let mut in_stock = mutants_in_loaded_modules(&self.build.manifest, loads);
            in_stock.retain(|&file, _| stock_files.has(file));
            let files = files_that_import(self.mutants, &in_stock);
            stock_files.retain(|file| files.contains(&file));
            imports.extend(in_stock);
        }
        let stock = self.measure_in_stock(&stock_files, loads, pool, times)?;
        Ok(MeasuredSuite {
            imports,
            baseline: fast_baseline.joined_with(stock.baseline),
            stock_files,
            known: known.joined_with(stock.known),
            reused_files: reused_in_fast.len() + stock.reused_files.len(),
            refused_by_fast,
            fast_cache,
            stock_cache: stock.cache,
        })
    }

    fn fast_suite(&self, refusals: Option<&BTreeMap<PathBuf, String>>) -> FastSuite {
        let imports = mutants_in_imports(&self.build.manifest);
        let mut files = files_that_import(self.mutants, &imports);
        let mut refused = StockFiles::default();
        if let Some(refusals) = refusals {
            if !self.mutants.is_empty() {
                files.extend(files_with_unnamed_imports(self.build));
            }
            refused = files
                .iter()
                .filter_map(|&file| {
                    let reason = refusals.get(self.path_of(file))?.clone();
                    Some((file, StockReason::RefusedByFastLoop(reason)))
                })
                .collect();
            files.retain(|&file| !refused.has(file));
        }
        FastSuite {
            imports,
            files,
            refused,
        }
    }

    fn measure_in_fast(
        &self,
        files: &BTreeSet<TestFileId>,
        pool: &mut WorkerPool,
        times: &mut PhaseTimes,
    ) -> Result<MeasuredLoop<'r>, RunError> {
        pool.add_run_loop(WorkerLaunch {
            program: self.settings.harness.worker(),
            build: self.build_directory.into(),
            kind: WorkerKind::Fast {
                settings: self.settings.fast.clone(),
            },
        });
        self.measure_files(RunLoop::Fast, files, None, pool, times)
    }

    fn measure_in_stock(
        &self,
        files: &StockFiles,
        loads: Option<StockLoads>,
        pool: &mut WorkerPool,
        times: &mut PhaseTimes,
    ) -> Result<MeasuredLoop<'r>, RunError> {
        if files.is_empty() {
            return Ok(MeasuredLoop::default());
        }
        timed(&mut times.build, || {
            let directory = self.instrumented_source;
            let written = write_instrumented_source(self.project, self.sources, directory)?;
            if written.mutants == self.build.manifest.mutants {
                Ok(())
            } else {
                Err(RunError::DifferentMutants)
            }
        })?;
        pool.add_run_loop(WorkerLaunch {
            program: self.settings.harness.stock_worker(),
            build: self.build_directory.into(),
            kind: WorkerKind::Stock {
                instrumented_source: self.instrumented_source.into(),
            },
        });
        let files = files.files().collect();
        self.measure_files(RunLoop::Stock, &files, loads, pool, times)
    }

    fn measure_files(
        &self,
        run_loop: RunLoop,
        files: &BTreeSet<TestFileId>,
        loads: Option<StockLoads>,
        pool: &mut WorkerPool,
        times: &mut PhaseTimes,
    ) -> Result<MeasuredLoop<'r>, RunError> {
        let settings = match run_loop {
            RunLoop::Fast => &self.settings.fast,
            RunLoop::Stock => &self.settings.stock,
        };
        let (cache, known) = timed(&mut times.cache_read, || {
            let directory = self.cache.filter(|_| !files.is_empty())?;
            let cache = ResultCache::open(
                directory,
                self.project,
                settings,
                self.build,
                self.outputs.clone(),
                files.clone(),
                loads,
            );
            let known = cache.load();
            Some((cache, known))
        })
        .unzip();
        let KnownResults { baseline, outcomes } = known.unwrap_or_default();
        let (reused_files, new): (BTreeSet<_>, BTreeSet<_>) =
            files.iter().partition(|&&file| baseline.has(file));
        let new = Vec::from_iter(new);
        let measured = timed(&mut times.baseline, || {
            measure_baseline(pool, run_loop, &new)
        })?;
        Ok(MeasuredLoop {
            cache,
            reused_files,
            baseline: measured.joined_with(baseline),
            known: outcomes,
        })
    }

    fn loads_of(&self, files: &StockFiles) -> Result<Option<StockLoads>, RunError> {
        if files.is_empty() {
            return Ok(None);
        }
        let paths: Vec<_> = files.files().map(|file| self.path_of(file)).collect();
        let loads = self.settings.loads_of(self.project.path(), &paths)?;
        Ok(Some(loads))
    }

    fn path_of(&self, file: TestFileId) -> &'r Path {
        self.build.manifest.test_files[file.0 as usize]
            .module
            .path()
    }
}

impl MeasuredSuite<'_> {
    pub fn files(&self) -> usize {
        self.baseline.measured.len() + self.baseline.excluded.len()
    }

    pub fn save(&self, new: &RunOutcomes) -> CacheUse {
        let in_fast = |file| {
            if self.refused_by_fast.has(file) {
                &self.refused_by_fast
            } else {
                &self.baseline
            }
        };
        let [fast, stock] = [self.fast_cache.as_ref(), self.stock_cache.as_ref()];
        let fast = fast.map(|cache| cache.save(in_fast, &self.known, new));
        let stock = stock.map(|cache| cache.save(|_| &self.baseline, &self.known, new));
        let fast = fast.unwrap_or_default();
        let stock = stock.unwrap_or_default();
        let (refused_files, refusals) = self.refusals(&fast, &stock);
        let unrepeatable_files = self
            .baseline
            .measured
            .iter()
            .filter(|(file, measured)| {
                !refused_files.contains(file)
                    && !self.baseline.interrupted.contains(file)
                    && !measured.is_fully_repeatable()
            })
            .count();
        CacheUse {
            reused_files: self.reused_files,
            files: self.files(),
            refusals,
            unrepeatable_files,
            written: fast.written.and(stock.written),
        }
    }

    fn refusals(
        &self,
        fast: &SavedResults,
        stock: &SavedResults,
    ) -> (BTreeSet<TestFileId>, BTreeMap<Refusal, usize>) {
        let of = |cache: &Option<ResultCache<'_>>, saved: &SavedResults| -> Vec<_> {
            let of_key = cache.iter().flat_map(ResultCache::refusals);
            let of_runs = saved
                .refusals
                .iter()
                .map(|(&file, refusal)| (file, refusal));
            let refusals = of_key.chain(of_runs);
            refusals
                .map(|(file, refusal)| (file, refusal.clone()))
                .collect()
        };
        let mut in_fast = of(&self.fast_cache, fast);
        in_fast.retain(|&(file, _)| !self.refused_by_fast.has(file));
        let mut refused_files = BTreeSet::new();
        let mut refusals = BTreeMap::new();
        for (file, refusal) in in_fast.into_iter().chain(of(&self.stock_cache, stock)) {
            refused_files.insert(file);
            *refusals.entry(refusal).or_default() += 1;
        }
        (refused_files, refusals)
    }
}

fn files_that_import(
    mutants: &BTreeSet<MutantId>,
    imports: &MutantsInImports,
) -> BTreeSet<TestFileId> {
    let has_mutant = |range: &MutantRange| {
        let after = range.first.saturating_add(range.count.get());
        mutants
            .range(MutantId(range.first)..MutantId(after))
            .next()
            .is_some()
    };
    imports
        .iter()
        .filter(|(_, ranges)| ranges.iter().any(has_mutant))
        .map(|(&file, _)| file)
        .collect()
}
