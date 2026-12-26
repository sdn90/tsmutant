use std::env;
use std::ffi::OsString;
use std::path::Path;

use crate::cache::refusal::Refusal;
use crate::modules::project::DEPENDENCY_DIRECTORY;

const NODE_OPTIONS: &str = "NODE_OPTIONS";
const NODE_PATH: &str = "NODE_PATH";
const VARIABLES_THAT_NAME_A_FILE: [&str; 4] = [
    "DYLD_INSERT_LIBRARIES",
    "LD_PRELOAD",
    "NODE_ICU_DATA",
    "OPENSSL_CONF",
];
const OPTIONS_WITHOUT_A_FILE: [&str; 20] = [
    "conditions",
    "deprecation",
    "disable-warning",
    "disallow-code-generation-from-strings",
    "enable-source-maps",
    "experimental-require-module",
    "experimental-strip-types",
    "experimental-vm-modules",
    "expose-gc",
    "max-old-space-size",
    "max-old-space-size-percentage",
    "max-semi-space-size",
    "pending-deprecation",
    "stack-trace-limit",
    "strip-types",
    "throw-deprecation",
    "trace-deprecation",
    "trace-uncaught",
    "trace-warnings",
    "warnings",
];

pub fn refuse_files_that_node_loads(
    project: &Path,
    variables: impl IntoIterator<Item = (OsString, OsString)>,
) -> Result<(), Refusal> {
    for (name, value) in variables {
        if value.is_empty() {
            continue;
        }
        if let Some(named) = VARIABLES_THAT_NAME_A_FILE
            .into_iter()
            .find(|variable| name == *variable)
        {
            return Err(Refusal::NodeLoadsFile(named.into()));
        }
        if name == NODE_OPTIONS
            && let Some(option) = option_that_can_name_a_file(&value.to_string_lossy())
        {
            return Err(Refusal::NodeLoadsFile(format!("{NODE_OPTIONS} {option}")));
        }
        if name == NODE_PATH
            && !env::split_paths(&value).all(|directory| is_install_of(project, &directory))
        {
            return Err(Refusal::NodeLoadsFile(NODE_PATH.into()));
        }
    }
    Ok(())
}

fn is_install_of(project: &Path, directory: &Path) -> bool {
    directory.ancestors().any(|above| {
        above.ends_with(DEPENDENCY_DIRECTORY)
            && above
                .parent()
                .is_some_and(|place| project.starts_with(place))
    })
}

fn option_that_can_name_a_file(options: &str) -> Option<String> {
    options
        .split_whitespace()
        .map(|option| option.split('=').next().unwrap_or(option))
        .find(|name| !is_without_a_file(name))
        .map(Into::into)
}

fn is_without_a_file(option: &str) -> bool {
    option.strip_prefix("--").is_some_and(|name| {
        let name = name.replace('_', "-");
        let name = name.strip_prefix("no-").unwrap_or(&name);
        OPTIONS_WITHOUT_A_FILE.contains(&name)
    })
}
