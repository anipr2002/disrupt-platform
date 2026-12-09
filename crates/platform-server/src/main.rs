//! `disrupt-platform`: the data platform's server, and uploading to it. What the
//! arguments mean is in `cli.rs`; everything else is in the library.

use std::io::Write;

use anyhow::Context;
use disrupt_platform_api::{Client, UploadRequest};
use disrupt_platform_server::cli::{self, Command};
use disrupt_platform_server::{Config, start};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .with_writer(std::io::stderr)
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = cli::parse(&args, |name| std::env::var(name).ok())
        .map_err(|why| anyhow::anyhow!("{why}\n\n{}", cli::USAGE))?;
    match command {
        Command::Help => {
            print!("{}", cli::USAGE);
            Ok(())
        }
        Command::Serve {
            listen,
            data,
            bucket,
            database,
            auth,
            upload_lifetime,
        } => {
            let running = start(Config {
                listen,
                data: data.clone(),
                bucket,
                database,
                auth,
                upload_lifetime,
            })
            .await?;
            // Tests and scripts wait for this line, and read the port from it.
            println!(
                "platform server listening on {} (data in {})",
                running.url(),
                data.display()
            );
            std::io::stdout().flush().context("stdout")?;
            tokio::select! {
                () = running.wait() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
            Ok(())
        }
        Command::Upload {
            server,
            files,
            device,
            key,
            api_key,
        } => tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
            let client = Client::new(&server)?;
            let client = match api_key {
                Some(credential) => client.signed_in_with(credential),
                None => client,
            };
            for file in files {
                let filename = file.file_name().map_or_else(
                    || file.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                );
                let recording = client.upload(
                    &file,
                    &UploadRequest {
                        filename,
                        device_name: device.clone(),
                        key: key.clone(),
                        ..UploadRequest::default()
                    },
                )?;
                println!(
                    "{}\t{}\t{} to {}",
                    recording.id, recording.path, recording.start, recording.end
                );
            }
            Ok(())
        })
        .await
        .context("uploading")?,
    }
}
