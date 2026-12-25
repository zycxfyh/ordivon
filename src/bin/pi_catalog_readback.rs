use clap::Parser;
use ordivon::pi::{Inputs, readback};
use std::{io, process::ExitCode};

fn main() -> ExitCode {
    let report = readback(&Inputs::parse());
    let stdout = io::stdout();
    let mut out = stdout.lock();
    if serde_json::to_writer(&mut out, &report).is_err()
        || io::Write::write_all(&mut out, b"\n").is_err()
    {
        return ExitCode::from(2);
    }
    ExitCode::from(report.exit_code())
}
