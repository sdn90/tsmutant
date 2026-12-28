use std::collections::BTreeMap;

use crate::baseline::file::Baseline;
use crate::baseline::routes::{RoutedBaseline, StockFiles};
use crate::modules::manifest::Manifest;
use crate::report::results::{MutantScope, PhaseTimes, RunResults};
use crate::report::summary::{CacheUse, Summary};
use crate::schedule::mutants::RunTotals;

fn empty_results() -> RunResults {
    RunResults {
        scope: MutantScope {
            changed_since: None,
            chosen: None,
            mutants_in_all_lines: 0,
        },
        manifest: Manifest {
            root: "/project".into(),
            modules: vec![],
            test_files: vec![],
            setup_files: vec![],
            mutants: vec![],
            modules_using_switch_name: vec![],
        },
        test_file_labels: vec![],
        baseline: RoutedBaseline::new(Baseline::default(), StockFiles::default()),
        coverage: BTreeMap::new(),
        statuses: BTreeMap::new(),
        closed: BTreeMap::new(),
        selections: BTreeMap::new(),
    }
}

fn cache_summary(unrepeatable_files: usize) -> String {
    let results = empty_results();
    let cache = CacheUse {
        reused_files: 1,
        files: 2,
        refusals: BTreeMap::new(),
        unrepeatable_files,
        written: Ok(()),
    };
    Summary {
        measured_files: 1,
        cache: Some(&cache),
        results: &results,
        times: PhaseTimes::default(),
        totals: RunTotals::default(),
        worker_starts: 0,
    }
    .to_string()
}

#[test]
fn cache_summary_prints_unrepeatable_files_only_when_nonzero() {
    let none = cache_summary(0);
    assert!(!none.contains("baseline runs did not repeat"), "{none}");
    let one = cache_summary(1);
    assert!(
        one.contains("  1 test files are not in the cache: baseline runs did not repeat\n"),
        "{one}"
    );
}
