//! Reads the usage limits of the coding agents on this computer, as the app does, and
//! prints them as JSON: `cargo run -p disrupt-usage-limits --example read`.

use disrupt_usage_limits::Limits;

#[tokio::main]
async fn main() -> Result<(), serde_json::Error> {
    let read = Limits::on_this_computer().read().await;
    println!("{}", serde_json::to_string_pretty(&read)?);
    Ok(())
}
