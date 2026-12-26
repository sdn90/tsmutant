use std::collections::BTreeSet;
use std::fs;

use serde_json::Value;

use crate::project::{Project, succeeded};

#[test]
fn a_stock_run_in_the_cloudflare_workers_pool_agrees_with_the_oracle() {
    let Some(project) = Project::cloudflare_workers() else {
        return;
    };
    let mutate = ["count", "notes", "price", "region", "unused"]
        .map(|module| ["--mutate".to_owned(), format!("src/{module}.ts")])
        .concat();
    let mutate: Vec<&str> = mutate.iter().map(String::as_str).collect();
    let stock = ["--run-loop", "stock", "--no-cache", "--jobs", "4"];
    let run = project.run_report(&[&stock[..], &mutate].concat());

    let report: Value = serde_json::from_slice(&fs::read(&run).unwrap()).unwrap();
    let files = report["files"].as_object().unwrap().values();
    let statuses: BTreeSet<_> = files
        .flat_map(|file| file["mutants"].as_array().unwrap())
        .map(|mutant| mutant["status"].as_str().unwrap())
        .collect();
    assert_eq!(statuses, ["Killed", "NoCoverage", "Timeout"].into());

    let options = ["--all", "--jobs", "4", "--limit", "15"];
    let (mut command, oracle) = project.oracle_command(&[&options[..], &mutate].concat());
    succeeded(&command.output().unwrap());
    let agreed = project.compare(&run, &oracle, &mutate);
    assert!(agreed.contains("G1 holds"), "{agreed}");
    assert!(agreed.contains("G2 holds"), "{agreed}");
    assert!(!agreed.contains("DIFFERENCE"), "{agreed}");
    for file in [run, oracle] {
        fs::remove_file(file).unwrap();
    }
}
