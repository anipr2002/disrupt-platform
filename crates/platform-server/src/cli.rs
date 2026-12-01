//! What the `disrupt-platform` program is asked to do, from its arguments:
//!
//! ```text
//! disrupt-platform [serve] [--listen 127.0.0.1:4890] [--data FOLDER]
//! disrupt-platform upload FILE... [--server http://127.0.0.1:4890] [--device NAME] [--key KEY]
//! ```
//!
//! `serve` also reads `DISRUPT_PLATFORM_LISTEN` and `DISRUPT_PLATFORM_DATA`, which the
//! flags override. Uploading with `--key` takes one file.

use std::net::SocketAddr;
use std::path::PathBuf;

/// Where the server listens unless told otherwise.
pub const DEFAULT_LISTEN: &str = "127.0.0.1:4890";
/// The folder it keeps its data in unless told otherwise, in the folder it is run from.
pub const DEFAULT_DATA: &str = "disrupt-platform-data";

/// What the program is asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Run the server.
    Serve {
        /// Where it listens.
        listen: SocketAddr,
        /// The folder of its catalogue and bucket.
        data: PathBuf,
    },
    /// Upload recordings to a server.
    Upload {
        /// The server's address.
        server: String,
        /// The files.
        files: Vec<PathBuf>,
        /// The device they came from.
        device: Option<String>,
        /// The key of the one file.
        key: Option<String>,
    },
    /// Say how it is used.
    Help,
}

/// How the program is used.
pub const USAGE: &str = "\
disrupt-platform: the data platform's server

  disrupt-platform [serve] [--listen 127.0.0.1:4890] [--data FOLDER]
      Keeps recordings in FOLDER/bucket and their catalogue in FOLDER/catalogue.sqlite3
      (FOLDER is ./disrupt-platform-data unless given, or DISRUPT_PLATFORM_DATA). Listens
      on this computer only until sign-in exists (or DISRUPT_PLATFORM_LISTEN).

  disrupt-platform upload FILE... [--server http://127.0.0.1:4890] [--device NAME] [--key KEY]
      Uploads MCAP files, as coming from the device NAME (added if new).
";

/// What `args` (without the program's name) and `env` ask for, or why they cannot be
/// understood.
pub fn parse(args: &[String], env: impl Fn(&str) -> Option<String>) -> Result<Command, String> {
    let mut rest = args.iter().peekable();
    let command = match rest.peek().map(|a| a.as_str()) {
        Some("upload") => {
            rest.next();
            "upload"
        }
        Some("serve") => {
            rest.next();
            "serve"
        }
        Some("help" | "--help" | "-h") => return Ok(Command::Help),
        _ => "serve",
    };
    let mut flags: Vec<(String, String)> = Vec::new();
    let mut files = Vec::new();
    while let Some(arg) = rest.next() {
        if let Some(flag) = arg.strip_prefix("--") {
            if flag == "help" {
                return Ok(Command::Help);
            }
            let (name, value) = match flag.split_once('=') {
                Some((name, value)) => (name.to_owned(), value.to_owned()),
                None => (
                    flag.to_owned(),
                    rest.next()
                        .cloned()
                        .ok_or_else(|| format!("--{flag} needs a value"))?,
                ),
            };
            flags.push((name, value));
        } else {
            files.push(PathBuf::from(arg));
        }
    }
    let flag = |name: &str| {
        flags
            .iter()
            .rev()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
    };
    let allowed: &[&str] = if command == "serve" {
        &["listen", "data"]
    } else {
        &["server", "device", "key"]
    };
    if let Some((name, _)) = flags.iter().find(|(n, _)| !allowed.contains(&n.as_str())) {
        return Err(format!("`{command}` takes no --{name}"));
    }
    if command == "serve" {
        if let Some(file) = files.first() {
            return Err(format!("`serve` takes no file: {}", file.display()));
        }
        let listen = flag("listen")
            .or_else(|| env("DISRUPT_PLATFORM_LISTEN"))
            .unwrap_or_else(|| DEFAULT_LISTEN.to_owned());
        let listen = listen.parse().map_err(|_| {
            format!("`{listen}` is not an address to listen on, such as 127.0.0.1:4890")
        })?;
        let data = flag("data")
            .or_else(|| env("DISRUPT_PLATFORM_DATA"))
            .unwrap_or_else(|| DEFAULT_DATA.to_owned());
        return Ok(Command::Serve {
            listen,
            data: PathBuf::from(data),
        });
    }
    if files.is_empty() {
        return Err("`upload` needs at least one file".into());
    }
    let key = flag("key");
    if key.is_some() && files.len() > 1 {
        return Err("--key names one recording, so upload one file with it".into());
    }
    Ok(Command::Upload {
        server: flag("server").unwrap_or_else(|| disrupt_platform_api::DEFAULT_ADDRESS.to_owned()),
        files,
        device: flag("device"),
        key,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_owned).collect()
    }

    fn none(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn no_arguments_should_serve_on_this_computer_from_a_folder_here() {
        assert_eq!(
            parse(&[], none),
            Ok(Command::Serve {
                listen: "127.0.0.1:4890".parse().unwrap_or_else(|_| unreachable!()),
                data: PathBuf::from("disrupt-platform-data"),
            })
        );
    }

    #[test]
    fn flags_should_override_the_environment() {
        let env = |name: &str| match name {
            "DISRUPT_PLATFORM_LISTEN" => Some("127.0.0.1:1".to_owned()),
            "DISRUPT_PLATFORM_DATA" => Some("/srv/env".to_owned()),
            _ => None,
        };

        let from_env = parse(&args("serve"), env);
        let from_flags = parse(&args("serve --listen 127.0.0.1:0 --data=/srv/flag"), env);

        assert!(
            matches!(&from_env, Ok(Command::Serve { listen, data }) if listen.port() == 1 && data == &PathBuf::from("/srv/env")),
            "{from_env:?}"
        );
        assert!(
            matches!(&from_flags, Ok(Command::Serve { listen, data }) if listen.port() == 0 && data == &PathBuf::from("/srv/flag")),
            "{from_flags:?}"
        );
    }

    #[test]
    fn an_upload_should_take_its_files_device_and_server() {
        assert_eq!(
            parse(
                &args("upload a.mcap b.mcap --device rover-1 --server 127.0.0.1:9"),
                none
            ),
            Ok(Command::Upload {
                server: "127.0.0.1:9".into(),
                files: vec![PathBuf::from("a.mcap"), PathBuf::from("b.mcap")],
                device: Some("rover-1".into()),
                key: None,
            })
        );
    }

    #[test]
    fn what_cannot_be_understood_should_be_said() {
        for (given, why) in [
            ("upload", "at least one file"),
            ("upload a.mcap b.mcap --key k", "one file"),
            ("serve --device x", "takes no --device"),
            ("serve --listen nowhere", "not an address"),
            ("serve --data", "needs a value"),
            ("serve a.mcap", "takes no file"),
        ] {
            let said = parse(&args(given), none);
            assert!(
                matches!(&said, Err(text) if text.contains(why)),
                "{given}: {said:?}"
            );
        }
    }

    #[test]
    fn help_should_be_given_when_asked_for() {
        assert_eq!(parse(&args("--help"), none), Ok(Command::Help));
        assert_eq!(parse(&args("upload --help"), none), Ok(Command::Help));
    }
}
