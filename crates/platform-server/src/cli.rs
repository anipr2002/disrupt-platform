//! What the `disrupt-platform` program is asked to do, from its arguments:
//!
//! ```text
//! disrupt-platform [serve] [--listen 127.0.0.1:4890] [--data FOLDER] [--bucket s3://NAME]
//! disrupt-platform upload FILE... [--server http://127.0.0.1:4890] [--device NAME] [--key KEY]
//! ```
//!
//! `serve` also reads `DISRUPT_PLATFORM_LISTEN`, `DISRUPT_PLATFORM_DATA` and
//! `DISRUPT_PLATFORM_BUCKET`, which the flags override. An S3 bucket's keys come only
//! from the environment, as AWS's own tools read them, so they never show in a list of
//! processes: `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, `AWS_REGION` and
//! `AWS_ENDPOINT_URL`; and `DISRUPT_PLATFORM_PUBLIC_ENDPOINT` and
//! `DISRUPT_PLATFORM_LINK_LIFETIME` (seconds) for its links. Uploading with `--key` takes
//! one file.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use crate::bucket::{Bucket, DEFAULT_LINK_LIFETIME, S3};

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
        /// Where recordings are kept.
        bucket: Bucket,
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

  disrupt-platform [serve] [--listen 127.0.0.1:4890] [--data FOLDER] [--bucket s3://NAME]
      Keeps recordings in FOLDER/bucket and their catalogue in FOLDER/catalogue.sqlite3
      (FOLDER is ./disrupt-platform-data unless given, or DISRUPT_PLATFORM_DATA). Listens
      on this computer only until sign-in exists (or DISRUPT_PLATFORM_LISTEN).

      With --bucket s3://NAME (or DISRUPT_PLATFORM_BUCKET), keeps recordings in that
      bucket of an S3-compatible store instead, reached with AWS_ACCESS_KEY_ID,
      AWS_SECRET_ACCESS_KEY, AWS_REGION (us-east-1 unless given) and AWS_ENDPOINT_URL
      (AWS itself unless given, such as http://127.0.0.1:9000 for MinIO). Recordings are
      read straight from the store, each read sent on to a link of its own that works for
      DISRUPT_PLATFORM_LINK_LIFETIME seconds (60 unless given), signed for
      DISRUPT_PLATFORM_PUBLIC_ENDPOINT when the app reaches the store at another address
      than the server does.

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
        &["listen", "data", "bucket"]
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
        let bucket = bucket(
            flag("bucket").or_else(|| env("DISRUPT_PLATFORM_BUCKET")),
            &env,
        )?;
        return Ok(Command::Serve {
            listen,
            data: PathBuf::from(data),
            bucket,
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

/// The bucket `named` (`s3://NAME`, or a folder when `None`), with what `env` says to
/// reach it.
fn bucket(named: Option<String>, env: &impl Fn(&str) -> Option<String>) -> Result<Bucket, String> {
    let Some(named) = named.filter(|n| !n.trim().is_empty()) else {
        return Ok(Bucket::Folder);
    };
    let Some(name) = named
        .trim()
        .strip_prefix("s3://")
        .map(|n| n.trim_end_matches('/'))
        .filter(|n| !n.is_empty() && !n.contains('/'))
    else {
        return Err(format!(
            "`{named}` is not a bucket: give one as s3://NAME, or none for a folder"
        ));
    };
    let set = |name: &str| env(name).filter(|value| !value.trim().is_empty());
    let needed =
        |key: &str| set(key).ok_or_else(|| format!("an S3 bucket needs {key} in the environment"));
    let link_lifetime = match set("DISRUPT_PLATFORM_LINK_LIFETIME") {
        None => DEFAULT_LINK_LIFETIME,
        Some(seconds) => Duration::from_secs(seconds.trim().parse().map_err(|_| {
            format!("DISRUPT_PLATFORM_LINK_LIFETIME is a number of seconds, not `{seconds}`")
        })?),
    };
    Ok(Bucket::S3(S3 {
        bucket: name.to_owned(),
        region: set("AWS_REGION")
            .or_else(|| set("AWS_DEFAULT_REGION"))
            .unwrap_or_else(|| "us-east-1".to_owned()),
        endpoint: set("AWS_ENDPOINT_URL"),
        public_endpoint: set("DISRUPT_PLATFORM_PUBLIC_ENDPOINT"),
        access_key_id: needed("AWS_ACCESS_KEY_ID")?,
        secret_access_key: needed("AWS_SECRET_ACCESS_KEY")?,
        link_lifetime,
    }))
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
                bucket: Bucket::Folder,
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
            matches!(&from_env, Ok(Command::Serve { listen, data, .. }) if listen.port() == 1 && data == &PathBuf::from("/srv/env")),
            "{from_env:?}"
        );
        assert!(
            matches!(&from_flags, Ok(Command::Serve { listen, data, .. }) if listen.port() == 0 && data == &PathBuf::from("/srv/flag")),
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

    fn minio_env(name: &str) -> Option<String> {
        match name {
            "AWS_ACCESS_KEY_ID" => Some("disrupt".into()),
            "AWS_SECRET_ACCESS_KEY" => Some("secret".into()),
            "AWS_ENDPOINT_URL" => Some("http://minio:9000".into()),
            "DISRUPT_PLATFORM_PUBLIC_ENDPOINT" => Some("http://127.0.0.1:4891".into()),
            "DISRUPT_PLATFORM_LINK_LIFETIME" => Some("600".into()),
            _ => None,
        }
    }

    #[test]
    fn an_s3_bucket_should_be_reached_as_the_environment_says() {
        let said = parse(&args("serve --bucket s3://recordings"), minio_env);

        assert_eq!(
            said,
            Ok(Command::Serve {
                listen: "127.0.0.1:4890".parse().unwrap_or_else(|_| unreachable!()),
                data: PathBuf::from("disrupt-platform-data"),
                bucket: Bucket::S3(S3 {
                    bucket: "recordings".into(),
                    region: "us-east-1".into(),
                    endpoint: Some("http://minio:9000".into()),
                    public_endpoint: Some("http://127.0.0.1:4891".into()),
                    access_key_id: "disrupt".into(),
                    secret_access_key: "secret".into(),
                    link_lifetime: Duration::from_secs(600),
                }),
            })
        );
    }

    #[test]
    fn an_s3_bucket_should_also_be_named_by_the_environment() {
        let env = |name: &str| match name {
            "DISRUPT_PLATFORM_BUCKET" => Some("s3://from-env".to_owned()),
            other => minio_env(other),
        };

        let said = parse(&args("serve"), env);

        assert!(
            matches!(&said, Ok(Command::Serve { bucket: Bucket::S3(s3), .. }) if s3.bucket == "from-env"),
            "{said:?}"
        );
    }

    #[test]
    fn an_s3_bucket_without_its_keys_or_name_should_be_refused() {
        let no_secret = |name: &str| match name {
            "AWS_SECRET_ACCESS_KEY" => None,
            other => minio_env(other),
        };
        let bad_lifetime = |name: &str| match name {
            "DISRUPT_PLATFORM_LINK_LIFETIME" => Some("a while".to_owned()),
            other => minio_env(other),
        };
        for (given, env, why) in [
            (
                "serve --bucket s3://r",
                &no_secret as &dyn Fn(&str) -> Option<String>,
                "AWS_SECRET_ACCESS_KEY",
            ),
            ("serve --bucket s3://r", &bad_lifetime, "number of seconds"),
            ("serve --bucket gs://r", &minio_env, "not a bucket"),
            ("serve --bucket s3://", &minio_env, "not a bucket"),
            ("serve --bucket s3://r/sub", &minio_env, "not a bucket"),
        ] {
            let said = parse(&args(given), env);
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
