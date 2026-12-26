use std::path::Path;
use std::process::{Command, Output};

use crate::oracle::error::OracleError;
use crate::oracle::report::Checkout;

pub fn checkout_of(root: &Path) -> Option<Checkout> {
    let commit = git(root, &["rev-parse", "HEAD"])?;
    let changes = git(root, &["status", "--porcelain", "--", "."])?;
    Some(Checkout {
        commit,
        dirty: !changes.is_empty(),
    })
}

fn git(root: &Path, arguments: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("--no-optional-locks")
        .arg("-C")
        .arg(root)
        .args(arguments)
        .output()
        .ok()?;
    output.status.success().then(|| text_of(&output))
}

pub fn node_version() -> Result<String, OracleError> {
    let program = "node";
    let output = Command::new(program)
        .arg("--version")
        .output()
        .map_err(|error| OracleError::Program { program, error })?;
    Ok(text_of(&output))
}

fn text_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}
