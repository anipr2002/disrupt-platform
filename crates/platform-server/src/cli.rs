//! What the `disrupt-platform` program is asked to do, from its arguments:
//!
//! ```text
//! disrupt-platform [serve] [--listen 127.0.0.1:4890] [--data FOLDER] [--bucket s3://NAME] [--auth URL]
//! disrupt-platform upload FILE... [--server http://127.0.0.1:4890] [--device NAME] [--key KEY]
//! ```
//!
//! `serve` also reads `DISRUPT_PLATFORM_LISTEN`, `DISRUPT_PLATFORM_DATA` and
//! `DISRUPT_PLATFORM_BUCKET`, which the flags override. An S3 bucket's keys come only
//! from the environment, as AWS's own tools read them, so they never show in a list of
//! processes: `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, `AWS_REGION` and
//! `AWS_ENDPOINT_URL`; and `DISRUPT_PLATFORM_PUBLIC_ENDPOINT` and
//! `DISRUPT_PLATFORM_LINK_LIFETIME` (seconds) for its links. A catalogue in PostgreSQL
//! is `DISRUPT_PLATFORM_DATABASE`, from the environment only, as it holds a password.
//! Sign-in is `--auth` or
//! `DISRUPT_PLATFORM_AUTH`, the sign-in service as the server reaches it, with
//! `DISRUPT_PLATFORM_ORGANIZATION`, and `DISRUPT_PLATFORM_AUTH_PUBLIC` and
//! `DISRUPT_PLATFORM_AUTH_ISSUER` where people reach it at another address. Uploading
//! with `--key` takes one file; to a server with sign-in, with the API key in
//! `DISRUPT_PLATFORM_API_KEY`, never a flag, so it never shows in a list of processes.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use disrupt_platform_api::Credential;

use crate::Database;
use crate::UPLOAD_LIFETIME;
use crate::auth::Auth;
use crate::bucket::{Bucket, DEFAULT_LINK_LIFETIME, S3};

/// Where the server listens unless told otherwise.
pub const DEFAULT_LISTEN: &str = "127.0.0.1:4890";
/// The folder it keeps its data in unless told otherwise, in the folder it is run from.
pub const DEFAULT_DATA: &str = "disrupt-platform-data";

/// What the program is asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(
    clippy::large_enum_variant,
    reason = "made once for each run of the program"
)]
pub enum Command {
    /// Run the server.
    Serve {
        /// Where it listens.
        listen: SocketAddr,
        /// The folder of its catalogue and bucket.
        data: PathBuf,
        /// Where recordings are kept.
        bucket: Bucket,
        /// The PostgreSQL its catalogue is in, if not SQLite.
        database: Option<Database>,
        /// Sign-in, if the server has it.
        auth: Option<Auth>,
        /// How long an upload link works.
        upload_lifetime: Duration,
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
        /// The organisation's API key, to a server with sign-in; never printed.
        api_key: Option<Credential>,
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
      on this computer only (or DISRUPT_PLATFORM_LISTEN), unless it has sign-in.

      With --bucket s3://NAME (or DISRUPT_PLATFORM_BUCKET), keeps recordings in that
      bucket of an S3-compatible store instead, reached with AWS_ACCESS_KEY_ID,
      AWS_SECRET_ACCESS_KEY, AWS_REGION (us-east-1 unless given) and AWS_ENDPOINT_URL
      (AWS itself unless given, such as http://127.0.0.1:9000 for MinIO). Recordings are
      read straight from the store, each read sent on to a link of its own that works for
      DISRUPT_PLATFORM_LINK_LIFETIME seconds (60 unless given), signed for
      DISRUPT_PLATFORM_PUBLIC_ENDPOINT when the app reaches the store at another address
      than the server does.

      With DISRUPT_PLATFORM_DATABASE (postgres://USER:PASSWORD@HOST/NAME), keeps the
      catalogue in that PostgreSQL instead of FOLDER.

      An upload link works for DISRUPT_PLATFORM_UPLOAD_LIFETIME seconds after it is
      given out (900 unless given); an upload started in time runs to its end.

      With --auth URL (or DISRUPT_PLATFORM_AUTH), the sign-in service as the server
      reaches it, answers only requests signed in to the organisation whose ID is
      DISRUPT_PLATFORM_ORGANIZATION, and may listen on any address. People reach the
      service at DISRUPT_PLATFORM_AUTH_PUBLIC (URL unless given), and its tokens are
      issued by DISRUPT_PLATFORM_AUTH_ISSUER (that address unless given).

  disrupt-platform upload FILE... [--server http://127.0.0.1:4890] [--device NAME] [--key KEY]
      Uploads MCAP files, as coming from the device NAME (added if new). To a server with
      sign-in, as the organisation's API key in DISRUPT_PLATFORM_API_KEY.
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
        &["listen", "data", "bucket", "auth"]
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
        let listen: SocketAddr = listen.parse().map_err(|_| {
            format!("`{listen}` is not an address to listen on, such as 127.0.0.1:4890")
        })?;
        let data = flag("data")
            .or_else(|| env("DISRUPT_PLATFORM_DATA"))
            .unwrap_or_else(|| DEFAULT_DATA.to_owned());
        let bucket = bucket(
            flag("bucket").or_else(|| env("DISRUPT_PLATFORM_BUCKET")),
            &env,
        )?;
        let auth = auth(flag("auth").or_else(|| env("DISRUPT_PLATFORM_AUTH")), &env)?;
        if !listen.ip().is_loopback() && auth.is_none() {
            return Err(format!(
                "{listen} is not this computer's own address, and with no sign-in (--auth) the server listens only on 127.0.0.1 or [::1]"
            ));
        }
        let database = match env("DISRUPT_PLATFORM_DATABASE").filter(|u| !u.trim().is_empty()) {
            None => None,
            Some(url) if url.starts_with("postgres://") || url.starts_with("postgresql://") => {
                Some(Database(url.trim().to_owned()))
            }
            Some(_) => {
                return Err(
                    "DISRUPT_PLATFORM_DATABASE is a PostgreSQL address, postgres://USER:PASSWORD@HOST/NAME".into(),
                );
            }
        };
        let upload_lifetime = match env("DISRUPT_PLATFORM_UPLOAD_LIFETIME")
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
        {
            None => UPLOAD_LIFETIME,
            Some(seconds) => Duration::from_secs(seconds.parse().map_err(|_| {
                format!("DISRUPT_PLATFORM_UPLOAD_LIFETIME is a number of seconds, not `{seconds}`")
            })?),
        };
        return Ok(Command::Serve {
            listen,
            data: PathBuf::from(data),
            bucket,
            database,
            auth,
            upload_lifetime,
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
        api_key: env("DISRUPT_PLATFORM_API_KEY")
            .map(|k| k.trim().to_owned())
            .filter(|k| !k.is_empty())
            .map(Credential::ApiKey),
    })
}

/// Sign-in through the service at `url`, if one is named, with what `env` says of it.
fn auth(
    url: Option<String>,
    env: &impl Fn(&str) -> Option<String>,
) -> Result<Option<Auth>, String> {
    let set = |name: &str| {
        env(name)
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
    };
    let Some(url) = url
        .map(|u| u.trim().trim_end_matches('/').to_owned())
        .filter(|u| !u.is_empty())
    else {
        return Ok(None);
    };
    let web = |name: &str, value: &str| {
        if value.starts_with("http://") || value.starts_with("https://") {
            Ok(())
        } else {
            Err(format!(
                "{name} is an http:// or https:// address, not `{value}`"
            ))
        }
    };
    web("the sign-in service", &url)?;
    let organization = set("DISRUPT_PLATFORM_ORGANIZATION").ok_or(
        "a server with sign-in needs DISRUPT_PLATFORM_ORGANIZATION, the ID of the organisation whose recordings it keeps",
    )?;
    let public_url = set("DISRUPT_PLATFORM_AUTH_PUBLIC")
        .map(|u| u.trim_end_matches('/').to_owned())
        .unwrap_or_else(|| url.clone());
    web("DISRUPT_PLATFORM_AUTH_PUBLIC", &public_url)?;
    let issuer = set("DISRUPT_PLATFORM_AUTH_ISSUER").unwrap_or_else(|| public_url.clone());
    Ok(Some(Auth {
        url,
        public_url,
        issuer,
        organization,
    }))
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
                database: None,
                auth: None,
                upload_lifetime: UPLOAD_LIFETIME,
            })
        );
    }

    #[test]
    fn sign_in_should_be_reached_as_the_flags_and_environment_say() {
        let env = |name: &str| match name {
            "DISRUPT_PLATFORM_ORGANIZATION" => Some("org_1".to_owned()),
            "DISRUPT_PLATFORM_AUTH_PUBLIC" => Some("https://sign-in.example.com/".to_owned()),
            _ => None,
        };

        let said = parse(
            &args("serve --listen 0.0.0.0:4890 --auth http://127.0.0.1:4894/"),
            env,
        );

        assert!(
            matches!(&said, Ok(Command::Serve { listen, auth: Some(auth), .. })
            if !listen.ip().is_loopback() && *auth == Auth {
                url: "http://127.0.0.1:4894".into(),
                public_url: "https://sign-in.example.com".into(),
                issuer: "https://sign-in.example.com".into(),
                organization: "org_1".into(),
            }),
            "{said:?}"
        );
    }

    #[test]
    fn a_catalogue_in_postgresql_should_be_named_by_the_environment_only() {
        let env = |name: &str| {
            (name == "DISRUPT_PLATFORM_DATABASE")
                .then(|| "postgres://platform:secret@127.0.0.1:4893/platform".to_owned())
        };
        let strange =
            |name: &str| (name == "DISRUPT_PLATFORM_DATABASE").then(|| "mysql://x".to_owned());

        let said = parse(&args("serve"), env);
        let as_flag = parse(&args("serve --database postgres://x"), none);

        assert!(
            matches!(&said, Ok(Command::Serve { database: Some(Database(url)), .. })
                if url == "postgres://platform:secret@127.0.0.1:4893/platform"),
            "{said:?}"
        );
        assert!(as_flag.is_err());
        assert!(parse(&args("serve"), strange).is_err());
    }

    #[test]
    fn listening_beyond_this_computer_with_no_sign_in_should_be_refused() {
        let said = parse(&args("serve --listen 0.0.0.0:4890"), none);

        assert!(said.is_err_and(|why| why.contains("no sign-in")));
    }

    #[test]
    fn sign_in_with_no_organisation_or_a_strange_address_should_be_refused() {
        let no_organisation = parse(&args("serve --auth http://127.0.0.1:4894"), none);
        let org =
            |name: &str| (name == "DISRUPT_PLATFORM_ORGANIZATION").then(|| "org_1".to_owned());
        let strange = parse(&args("serve --auth 127.0.0.1:4894"), org);

        assert!(no_organisation.is_err_and(|why| why.contains("DISRUPT_PLATFORM_ORGANIZATION")));
        assert!(strange.is_err_and(|why| why.contains("http://")));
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
                api_key: None,
            })
        );
    }

    #[test]
    fn an_upload_should_sign_in_with_the_api_key_in_the_environment() {
        let env = |name: &str| (name == "DISRUPT_PLATFORM_API_KEY").then(|| "dsp_key".to_owned());

        let said = parse(&args("upload a.mcap"), env);

        assert!(
            matches!(&said, Ok(Command::Upload { api_key: Some(Credential::ApiKey(key)), .. }) if key == "dsp_key"),
            "{said:?}"
        );
        assert!(!format!("{said:?}").contains("dsp_key"));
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
                database: None,
                auth: None,
                upload_lifetime: UPLOAD_LIFETIME,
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
    fn upload_links_should_last_as_long_as_the_environment_says_and_fifteen_minutes_unless_it_does()
    {
        let lifetime = |env: &dyn Fn(&str) -> Option<String>| match parse(&args("serve"), env) {
            Ok(Command::Serve {
                upload_lifetime, ..
            }) => Ok(upload_lifetime),
            other => Err(format!("{other:?}")),
        };
        let given = |seconds: &'static str| {
            move |name: &str| {
                (name == "DISRUPT_PLATFORM_UPLOAD_LIFETIME").then(|| seconds.to_owned())
            }
        };

        assert_eq!(lifetime(&none), Ok(Duration::from_secs(900)));
        assert_eq!(lifetime(&given("120")), Ok(Duration::from_secs(120)));
        assert!(
            matches!(lifetime(&given("soon")), Err(text) if text.contains("number of seconds")),
        );
    }

    #[test]
    fn help_should_be_given_when_asked_for() {
        assert_eq!(parse(&args("--help"), none), Ok(Command::Help));
        assert_eq!(parse(&args("upload --help"), none), Ok(Command::Help));
    }
}
