use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::path::Path;

use crate::modules::manifest::{Manifest, ModuleId, MutantRecord};
use crate::mutants::id::MutantId;
use crate::run::{RunError, mutants_in_scope};

fn ids(numbers: &[u32]) -> BTreeSet<MutantId> {
    numbers
        .iter()
        .map(|&number| MutantId(NonZeroU32::new(number).unwrap()))
        .collect()
}

fn project_with_mutants(numbers: &[u32]) -> Manifest {
    Manifest {
        root: "/project".into(),
        modules: vec![],
        test_files: vec![],
        setup_files: vec![],
        mutants: ids(numbers)
            .into_iter()
            .map(|MutantId(id)| MutantRecord {
                id,
                module: ModuleId::from_path(Path::new("/project/a.ts")).unwrap(),
                mutator: "BooleanLiteral".into(),
                start_byte: 0,
                end_byte: 4,
                replacement: "false".into(),
            })
            .collect(),
        modules_using_switch_name: vec![],
    }
}

#[test]
fn chosen_mutants_and_changed_lines_each_narrow_the_scope() {
    let manifest = project_with_mutants(&[1, 2, 3, 4]);
    let scope = |changed: Option<&[u32]>, chosen: Option<&[u32]>| {
        let chosen = chosen.map(ids);
        mutants_in_scope(&manifest, changed.map(ids), chosen.as_ref()).unwrap()
    };
    assert_eq!(scope(None, None), ids(&[1, 2, 3, 4]));
    assert_eq!(scope(None, Some(&[2, 4])), ids(&[2, 4]));
    assert_eq!(scope(Some(&[1, 2]), None), ids(&[1, 2]));
    assert_eq!(scope(Some(&[1, 2]), Some(&[2, 4])), ids(&[2]));
    assert_eq!(scope(Some(&[1]), Some(&[4])), ids(&[]));
}

#[test]
fn a_chosen_mutant_that_the_project_does_not_have_is_an_error() {
    let manifest = project_with_mutants(&[1, 2]);
    for changed in [None, Some(ids(&[1]))] {
        let error = mutants_in_scope(&manifest, changed, Some(&ids(&[2, 9]))).unwrap_err();
        assert!(matches!(error, RunError::UnknownMutant(number) if number.get() == 9));
    }
}
