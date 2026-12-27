use std::process::ExitCode;

mod baseline;
mod cache;
mod changes;
mod cli;
#[cfg_attr(not(test), expect(dead_code))]
mod config;
mod differential;
mod modules;
#[cfg_attr(not(test), expect(dead_code))]
mod mutants;
mod oracle;
mod report;
mod run;
mod schedule;
mod suite;
mod verdict;
mod workers;

fn main() -> ExitCode {
    cli::run()
}
