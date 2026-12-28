use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use oxc::diagnostics::Diagnostics;
use oxc::transformer_plugins::ReplaceGlobalDefinesConfig;

use crate::baseline::routes::StockReason;
use crate::modules::resolve::ModuleAlias;
use crate::workers::error::WorkerError;
use crate::workers::files::HarnessFiles;
use crate::workers::run_loop::LoopChoice;
use crate::workers::settings::{
    CoverageGlobs, StockLoads, StockSettings, StockSpecEntry, resolve_settings,
    resolve_stock_settings,
};

pub struct RunSettings {
    pub harness: HarnessFiles,
    pub fast: PathBuf,
    pub stock: PathBuf,
}

pub struct ResolvedSuite {
    pub test_files: Vec<PathBuf>,
    pub specs: Vec<StockSpecEntry>,
    pub fast_setup_files: Vec<PathBuf>,
    pub coverage: CoverageGlobs,
    pub aliases: Vec<ModuleAlias>,
    pub plan: RoutePlan,
    pub defines: Option<ReplaceGlobalDefinesConfig>,
}

pub enum RoutePlan {
    AllInFast,
    AllInStock {
        loads: StockLoads,
        reason: StockReason,
    },
    ByFile {
        refusals: BTreeMap<PathBuf, String>,
    },
}

impl RunSettings {
    pub fn below(directory: &Path) -> Result<Self, WorkerError> {
        Ok(Self {
            harness: HarnessFiles::write(directory.join("harness"))?,
            fast: directory.join("settings.json"),
            stock: directory.join("stock-settings.json"),
        })
    }

    pub fn resolve(
        &self,
        project: &Path,
        choice: LoopChoice,
    ) -> Result<ResolvedSuite, WorkerError> {
        let all_in_stock = |reason| {
            let StockSettings {
                test_files,
                specs,
                loads,
                coverage,
            } = resolve_stock_settings(&self.harness, project, &self.stock, None)?;
            let plan = RoutePlan::AllInStock { loads, reason };
            Ok(ResolvedSuite {
                test_files,
                specs,
                fast_setup_files: vec![],
                coverage,
                aliases: vec![],
                plan,
                defines: None,
            })
        };
        if choice == LoopChoice::Stock {
            return all_in_stock(StockReason::Chosen);
        }
        let settings = resolve_settings(&self.harness, project, &self.fast)?;
        let plan = match (choice, settings.project_refusal) {
            (LoopChoice::Auto, Some(reason)) => {
                return all_in_stock(StockReason::RefusedByFastLoop(reason));
            }
            (LoopChoice::Auto, None) => RoutePlan::ByFile {
                refusals: settings.file_refusals,
            },
            (LoopChoice::Fast | LoopChoice::Stock, _) => RoutePlan::AllInFast,
        };
        let defines = match (choice, parse_defines(&settings.replace_defines)) {
            (_, Ok(defines)) => defines,
            (LoopChoice::Auto, Err(_)) => {
                let reason = "project setting: define".into();
                return all_in_stock(StockReason::RefusedByFastLoop(reason));
            }
            (LoopChoice::Fast | LoopChoice::Stock, Err(errors)) => {
                let messages: Vec<_> = errors.iter().map(ToString::to_string).collect();
                return Err(WorkerError::Define(messages.join("; ")));
            }
        };
        Ok(ResolvedSuite {
            test_files: settings.test_files,
            specs: vec![],
            fast_setup_files: settings.setup_files,
            coverage: CoverageGlobs {
                include: settings.coverage_include,
                exclude: settings.coverage_exclude,
            },
            aliases: settings.aliases,
            plan,
            defines,
        })
    }

    pub fn loads_of(
        &self,
        project: &Path,
        test_files: &[&Path],
    ) -> Result<StockLoads, WorkerError> {
        resolve_stock_settings(&self.harness, project, &self.stock, Some(test_files))
            .map(|settings| settings.loads)
    }
}

fn parse_defines(
    defines: &[(String, String)],
) -> Result<Option<ReplaceGlobalDefinesConfig>, Diagnostics> {
    (!defines.is_empty())
        .then(|| ReplaceGlobalDefinesConfig::new(defines))
        .transpose()
}
