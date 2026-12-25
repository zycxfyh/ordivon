use clap::Parser;
use ordivon::{network::DEFAULT_PORT, network_mcp::NetworkServer};
use rmcp::ServiceExt;
use std::num::NonZeroU16;

#[derive(Parser)]
#[command(about = "Serve the read-only Network tool over local MCP stdio")]
struct Args {
    #[arg(long, default_value_t=NonZeroU16::new(DEFAULT_PORT).unwrap())]
    port: NonZeroU16,
}
#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    NetworkServer(Args::parse().port)
        .serve(rmcp::transport::stdio())
        .await?
        .waiting()
        .await?;
    Ok(())
}
