use std::collections::BTreeMap;
use std::fmt::{self, Display, Formatter};
use std::io;

use crate::baseline::routes::{FileRoute, StockReason};
use crate::cache::refusal::Refusal;
use crate::mutants::switch::SWITCH;
use crate::report::document::ReportedStatus;
use crate::report::results::{MutantScope, PhaseTimes, RunResults};
use crate::schedule::mutants::RunTotals;
use crate::schedule::work::SuspectFailures;
use crate::suite::file::TestFileId;
use crate::verdict::Status;

pub struct CacheUse {
    pub reused_files: usize,
    pub files: usize,
    pub refusals: BTreeMap<Refusal, usize>,
    pub unrepeatable_files: usize,
    pub written: io::Result<()>,
}

pub struct Summary<'r> {
    pub measured_files: usize,
    pub cache: Option<&'r CacheUse>,
    pub results: &'r RunResults,
    pub times: PhaseTimes,
    pub totals: RunTotals,
    pub worker_starts: u32,
}

impl Display for Summary<'_> {
    fn fmt(&self, out: &mut Formatter<'_>) -> fmt::Result {
        let mut counts: BTreeMap<ReportedStatus, usize> = BTreeMap::new();
        for status in self.results.statuses.values() {
            *counts.entry(ReportedStatus::from(status)).or_default() += 1;
        }
        writeln!(out, "{} mutants", self.results.statuses.len())?;
        self.fmt_scope(out)?;
        for (status, count) in counts {
            writeln!(out, "  {:<13}{count}", format!("{status:?}"))?;
        }
        self.fmt_files_in_stock(out)?;
        self.fmt_excluded_files(out)?;
        self.fmt_files_with_known_failures(out)?;
        self.fmt_not_checked_mutants(out)?;
        self.fmt_modules_using_switch_name(out)?;
        self.fmt_checked_selections(out)?;
        self.fmt_suspect_failures(out)?;
        self.fmt_cache(out)?;
        let PhaseTimes {
            settings,
            build,
            cache_read,
            baseline,
            mutants,
            cache_write,
        } = self.times;
        writeln!(out, "wall time")?;
        for (phase, time) in [
            ("settings", settings),
            ("build", build),
            ("cache read", cache_read),
            ("baseline", baseline),
            ("mutants", mutants),
            ("cache write", cache_write),
        ] {
            writeln!(out, "  {phase:<13}{:.2} s", time.as_secs_f64())?;
        }
        writeln!(out, "{} test files measured", self.measured_files)?;
        let RunTotals {
            runs,
            reused: _,
            load,
            tests,
            worker,
        } = self.totals;
        writeln!(
            out,
            "{runs} evidence runs: {:.2} s in workers, of which {:.2} s load and {:.2} s tests. {} worker starts",
            worker.as_secs_f64(),
            load.as_secs_f64(),
            tests.as_secs_f64(),
            self.worker_starts
        )
    }
}

impl Summary<'_> {
    fn fmt_scope(&self, out: &mut Formatter<'_>) -> fmt::Result {
        let MutantScope {
            changed_since,
            chosen,
            mutants_in_all_lines,
        } = &self.results.scope;
        let part = match (changed_since, chosen) {
            (None, None) => return Ok(()),
            (Some(revision), None) if self.results.statuses.is_empty() => {
                return writeln!(out, "no mutant is in a line that differs from {revision}");
            }
            (Some(revision), Some(_)) if self.results.statuses.is_empty() => {
                return writeln!(
                    out,
                    "no chosen mutant is in a line that differs from {revision}"
                );
            }
            (Some(revision), None) => format!("those in lines that differ from {revision}"),
            (None, Some(_)) => "those chosen by number".into(),
            (Some(revision), Some(_)) => {
                format!("those chosen by number, in lines that differ from {revision}")
            }
        };
        writeln!(
            out,
            "this run covers only a part of the {mutants_in_all_lines} mutants: {part}"
        )
    }

    fn fmt_cache(&self, out: &mut Formatter<'_>) -> fmt::Result {
        let Some(CacheUse {
            reused_files,
            files,
            refusals,
            unrepeatable_files,
            written,
        }) = self.cache
        else {
            return Ok(());
        };
        writeln!(
            out,
            "from the cache: the baseline of {reused_files} of {files} test files, {} evidence runs",
            self.totals.reused
        )?;
        for (refusal, files) in refusals {
            writeln!(out, "  {files} test files are not in the cache: {refusal}")?;
        }
        if *unrepeatable_files > 0 {
            writeln!(
                out,
                "  {unrepeatable_files} test files are not in the cache: baseline runs did not repeat"
            )?;
        }
        if let Err(error) = written {
            writeln!(out, "  cannot write the cache: {error}")?;
        }
        Ok(())
    }

    fn fmt_modules_using_switch_name(&self, out: &mut Formatter<'_>) -> fmt::Result {
        let modules = &self.results.manifest.modules_using_switch_name;
        if modules.is_empty() {
            return Ok(());
        }
        writeln!(
            out,
            "{} source files have no mutants, because they use the name {SWITCH}",
            modules.len()
        )?;
        for module in modules {
            writeln!(out, "  {}", self.results.path_in_project(module.path()))?;
        }
        Ok(())
    }

    fn fmt_checked_selections(&self, out: &mut Formatter<'_>) -> fmt::Result {
        let unusable = self.results.unusable_selections();
        writeln!(
            out,
            "{} covering selections checked with no mutant, {} not usable",
            self.results.selections.len(),
            unusable.len()
        )?;
        for selection in unusable {
            let file = self.results.test_file_path(selection.file);
            writeln!(out, "  {file}: {} tests", selection.tests.len())?;
        }
        Ok(())
    }

    fn fmt_suspect_failures(&self, out: &mut Formatter<'_>) -> fmt::Result {
        let SuspectFailures { seen, not_repeated } = self.results.suspect_failures();
        writeln!(
            out,
            "{seen} suspect failures, which can depend on processor time, ran one more time. {not_repeated} did not repeat"
        )
    }

    fn fmt_files_in_stock(&self, out: &mut Formatter<'_>) -> fmt::Result {
        let mut files_by_reason: BTreeMap<&str, Vec<TestFileId>> = BTreeMap::new();
        for (file, route) in self.results.baseline.routes() {
            if let FileRoute::Stock(StockReason::RefusedByFastLoop(reason)) = route {
                files_by_reason.entry(reason).or_default().push(file);
            }
        }
        if files_by_reason.is_empty() {
            return Ok(());
        }
        writeln!(
            out,
            "{} test files ran in stock vitest, because the fast run loop does not support them",
            files_by_reason.values().map(Vec::len).sum::<usize>()
        )?;
        for (reason, files) in files_by_reason {
            match files[..] {
                [file] => writeln!(out, "  {}: {reason}", self.results.test_file_path(file))?,
                _ => writeln!(out, "  {} files: {reason}", files.len())?,
            }
        }
        Ok(())
    }

    fn fmt_excluded_files(&self, out: &mut Formatter<'_>) -> fmt::Result {
        let excluded: Vec<_> = self.results.baseline.excluded().collect();
        if excluded.is_empty() {
            return Ok(());
        }
        writeln!(
            out,
            "{} test files are excluded. The verdicts do not include them",
            excluded.len()
        )?;
        for (file, reason) in excluded {
            writeln!(out, "  {}: {reason}", self.results.test_file_path(file))?;
        }
        Ok(())
    }

    fn fmt_files_with_known_failures(&self, out: &mut Formatter<'_>) -> fmt::Result {
        let baseline = &self.results.baseline;
        let count = baseline.files_with_known_failures().count();
        if count == 0 {
            return Ok(());
        }
        writeln!(
            out,
            "{count} test files are kept with known failing tests. The verdicts ignore the results of these tests"
        )?;
        for (file, failures) in baseline.files_with_known_failures() {
            let path = self.results.test_file_path(file);
            for (test, message) in failures {
                let test = test.as_str();
                writeln!(
                    out,
                    "  {path}: the test \"{test}\" fails without a mutant: {message}"
                )?;
            }
        }
        Ok(())
    }

    fn fmt_not_checked_mutants(&self, out: &mut Formatter<'_>) -> fmt::Result {
        if !self.results.baseline.has_incomplete_files() {
            return Ok(());
        }
        let statuses = self.results.statuses.values();
        let not_checked = statuses.filter(|status| matches!(status, Status::NotChecked { .. }));
        writeln!(
            out,
            "{} mutants are not checked (Ignored): a test file that is excluded or has known failing tests can reach them, and no test detects them",
            not_checked.count()
        )
    }
}
