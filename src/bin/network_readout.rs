use clap::Parser;
use ordivon::network::{DEFAULT_PORT, Readout, Scope, read};
use std::{num::NonZeroU16, process::ExitCode};

#[derive(Parser)]
#[command(about = "Read bounded aggregate Windows or WSL probe observations from local Prometheus")]
struct Args {
    #[arg(value_enum)]
    scope: Scope,
    #[arg(long, default_value_t = i128::from(DEFAULT_PORT), allow_negative_numbers = true)]
    port: i128,
}
fn main() -> ExitCode {
    let args = Args::parse();
    let result = u16::try_from(args.port)
        .ok()
        .and_then(NonZeroU16::new)
        .map(|port| read(args.scope, port))
        .unwrap_or_else(|| Readout::unavailable(args.scope));
    println!(
        "{}",
        serde_json::to_string(&result).expect("finite observation")
    );
    ExitCode::from(result.exit_code())
}
