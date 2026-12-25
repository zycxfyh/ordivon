// SPDX-License-Identifier: Apache-2.0
use ordivon::research::{Standing, verify};
use serde_json::json;
use std::{env, io, process::ExitCode};

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let result = match env::current_dir() {
        Ok(repo) => verify(&repo, io::stdin().lock()).await,
        Err(e) => Err(e.to_string()),
    };
    match result {
        Ok(report) => {
            println!(
                "{}",
                serde_json::to_string(&report).expect("serializable triad")
            );
            if report.status == Standing::Accepted {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        Err(reason) => {
            println!("{}", json!({"status":"invalid_input","reason":reason}));
            ExitCode::from(2)
        }
    }
}
