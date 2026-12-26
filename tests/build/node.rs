use std::path::Path;
use std::process::Command;

use serde_json::Value;

pub fn run_node(script: &str, arguments: &[&Path]) -> Value {
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(script);
    let output = Command::new("node")
        .arg("--disable-warning=ExperimentalWarning")
        .arg(script)
        .args(arguments)
        .output()
        .expect("node is installed");
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{errors}");
    serde_json::from_slice(&output.stdout).unwrap()
}
