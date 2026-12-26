use std::collections::BTreeSet;

use crate::suite::file::TestName;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TimeSensitivity {
    Nowhere,
    EverywhereExcept { steady_tests: BTreeSet<TestName> },
}

impl TimeSensitivity {
    pub fn affects_failure_of(&self, test: Option<&TestName>) -> bool {
        match self {
            Self::Nowhere => false,
            Self::EverywhereExcept { steady_tests } => {
                test.is_none_or(|test| !steady_tests.contains(test))
            }
        }
    }

    pub fn join(self, other: Self) -> Self {
        match (self, other) {
            (Self::Nowhere, sensitivity) | (sensitivity, Self::Nowhere) => sensitivity,
            (
                Self::EverywhereExcept { steady_tests },
                Self::EverywhereExcept {
                    steady_tests: others,
                },
            ) => Self::EverywhereExcept {
                steady_tests: &steady_tests & &others,
            },
        }
    }
}
