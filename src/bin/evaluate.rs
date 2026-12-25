use clap::Parser;
use ordivon::evals::{Family, Report, evaluate};
use std::{path::PathBuf, process::ExitCode};

/// Grade an isolated candidate against an independent Git-bound fixture; never execute candidate code.
#[derive(Parser)]
struct Args {
    #[arg(value_enum)]
    family: Family,
    candidate: PathBuf,
    /// Trusted Ordivon checkout containing src/evals.rs and evals/; not the candidate directory.
    #[arg(long, default_value = ".")]
    repository: PathBuf,
}
fn main() -> ExitCode {
    let a = Args::parse();
    let report = evaluate(&a.repository, a.family, &a.candidate);
    println!(
        "{}",
        serde_json::to_string(&report).expect("bounded grade is JSON")
    );
    match report {
        Report::Accepted { .. } => ExitCode::SUCCESS,
        Report::Rejected { .. } => ExitCode::FAILURE,
        Report::Unknown { .. } => ExitCode::from(2),
    }
}
