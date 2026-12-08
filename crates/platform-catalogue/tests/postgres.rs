//! The catalogue in a real PostgreSQL, in Docker: the same calls answer the same as in
//! SQLite, its audit log refuses to be changed there too, and it shares its database
//! with the sign-in service's tables.
//!
//! One container serves the tests running, removed when the last lets go of it (and by
//! itself after half an hour, should a test process be killed); each test has a database
//! of its own in it. `DISRUPT_SKIP_POSTGRES=1` skips these tests on a computer without
//! Docker.

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "tests")]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use disrupt_platform_catalogue::{
    AttachmentEntry, Catalogue, ChannelEntry, ChunkEntry, DeviceFilter, Index, MetadataEntry,
    NewDevice, NewRecording, RecordingFilter, SchemaEntry, Sort, TopicFilter, fresh_id,
};

const IMAGE: &str = "postgres:16";
const PASSWORD: &str = "disrupt-test";
const T0: u64 = 1_764_000_000_000_000_000;
const S: u64 = 1_000_000_000;

struct Postgres {
    name: String,
    port: u16,
}

static SHARED: Mutex<Weak<Postgres>> = Mutex::new(Weak::new());

fn docker(args: &[&str]) -> String {
    let out = Command::new("docker")
        .args(args)
        .output()
        .expect("docker, which these tests need (DISRUPT_SKIP_POSTGRES=1 skips them)");
    assert!(
        out.status.success(),
        "docker {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

impl Postgres {
    fn start() -> Self {
        let name = format!("disrupt-catalogue-postgres-{}", fresh_id("pg").unwrap());
        docker(&[
            "run",
            "--detach",
            "--rm",
            "--name",
            &name,
            "--label",
            "disrupt.test=platform-postgres",
            "--memory",
            "256m",
            "--publish",
            "127.0.0.1::5432",
            "--env",
            &format!("POSTGRES_PASSWORD={PASSWORD}"),
            "--entrypoint",
            "timeout",
            IMAGE,
            "1800",
            "docker-entrypoint.sh",
            "postgres",
            "-c",
            "fsync=off",
        ]);
        let port = docker(&["port", &name, "5432/tcp"]);
        let port = port
            .lines()
            .find(|line| line.starts_with("127.0.0.1"))
            .and_then(|line| line.rsplit(':').next())
            .and_then(|port| port.parse().ok())
            .expect("a port on loopback");
        let postgres = Self { name, port };
        // While it first sets itself up it listens on no port, so the first connection
        // over TCP is to the server that stays.
        let until = Instant::now() + Duration::from_secs(60);
        while postgres::Client::connect(&postgres.url("postgres"), postgres::NoTls).is_err() {
            assert!(Instant::now() < until, "PostgreSQL did not start");
            std::thread::sleep(Duration::from_millis(200));
        }
        postgres
    }

    fn url(&self, database: &str) -> String {
        format!(
            "postgres://postgres:{PASSWORD}@127.0.0.1:{}/{database}",
            self.port
        )
    }

    /// A new, empty database of its own, by its URL.
    fn database(&self) -> String {
        let name = fresh_id("t").unwrap().to_lowercase();
        let mut admin = postgres::Client::connect(&self.url("postgres"), postgres::NoTls).unwrap();
        admin
            .batch_execute(&format!("CREATE DATABASE {name}"))
            .unwrap();
        self.url(&name)
    }
}

impl Drop for Postgres {
    fn drop(&mut self) {
        let _ = Command::new("docker")
            .args(["rm", "--force", &self.name])
            .output();
    }
}

/// The PostgreSQL the running tests share, or `None` when `DISRUPT_SKIP_POSTGRES` is set.
fn postgres() -> Option<Arc<Postgres>> {
    if std::env::var_os("DISRUPT_SKIP_POSTGRES").is_some() {
        eprintln!("DISRUPT_SKIP_POSTGRES is set: skipped");
        return None;
    }
    let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(running) = shared.upgrade() {
        return Some(running);
    }
    let started = Arc::new(Postgres::start());
    *shared = Arc::downgrade(&started);
    Some(started)
}

fn schema(name: &str) -> SchemaEntry {
    SchemaEntry {
        id: 1,
        name: name.into(),
        encoding: "ros2msg".into(),
        data: format!("# {name}\nfloat64 x").into_bytes(),
    }
}

/// An index of `topics`, each on schema `name` (or none for the empty name), over
/// `seconds` from `start`, with a chunk a second, an attachment and a metadata record.
fn index(start: u64, seconds: u64, topics: &[(&str, &str)]) -> Index {
    let mut schemas = Vec::new();
    let mut channels = Vec::new();
    for (at, (topic, schema_name)) in topics.iter().enumerate() {
        let id = u16::try_from(at).unwrap();
        let schema_id = (!schema_name.is_empty()).then(|| {
            let mut kept = schema(schema_name);
            kept.id = id + 1;
            schemas.push(kept);
            id + 1
        });
        channels.push(ChannelEntry {
            id,
            topic: (*topic).into(),
            message_encoding: "cdr".into(),
            schema_id,
            metadata: BTreeMap::from([("offered_qos_profiles".into(), String::new())]),
            message_count: (at % 2 == 0).then_some(10 * seconds),
        });
    }
    let chunks = (0..seconds)
        .map(|s| ChunkEntry {
            offset: 100 + s * 1000,
            length: 1000,
            message_start_time: start + s * S,
            message_end_time: start + (s + 1) * S - 1,
            compression: "zstd".into(),
            compressed_size: 900,
            uncompressed_size: 4000,
            message_indexes: BTreeMap::from([(0, 100 + s * 1000 + 900), (1, 100 + s * 1000 + 950)]),
            message_index_length: 100,
        })
        .collect();
    Index {
        start,
        end: start + seconds * S,
        message_count: 10 * seconds * topics.len() as u64,
        schemas,
        channels,
        chunks,
        attachments: vec![AttachmentEntry {
            offset: 50,
            length: 40,
            log_time: start,
            create_time: start,
            data_size: 8,
            name: "calibration.yaml".into(),
            media_type: "text/yaml".into(),
        }],
        metadata: vec![MetadataEntry {
            offset: 10,
            length: 30,
            name: "robot".into(),
        }],
    }
}

/// The same changes made to `catalogue`, whichever database it is in.
fn fill(catalogue: &mut Catalogue) {
    for name in ["rover-2", "Rover-1", "arm_1"] {
        catalogue
            .add_device(
                &NewDevice {
                    name: name.into(),
                    properties: r#"{"site":"lab"}"#.into(),
                },
                "usr_ada",
            )
            .unwrap();
    }
    let added = [
        (
            "rec_A",
            Some("rover-2"),
            None,
            "b.mcap",
            3,
            &[("/imu", "sensor_msgs/Imu"), ("/log", "")][..],
        ),
        (
            "rec_B",
            Some("Rover-1"),
            Some("drive-1"),
            "a.mcap",
            0,
            &[("/imu", "sensor_msgs/Imu")][..],
        ),
        (
            "rec_C",
            None,
            // The ID of a recording added after it: asked for by it, this one is found.
            Some("rec_D"),
            "c.mcap",
            5,
            &[("/pose", "geometry_msgs/Pose"), ("/imu", "sensor_msgs/Imu")][..],
        ),
        (
            "rec_D",
            Some("arm_1"),
            None,
            "a.mcap",
            9,
            &[("/joint", "sensor_msgs/JointState")][..],
        ),
        ("rec_E", None, None, "e.mcap", 2, &[("/gone", "")][..]),
    ];
    for (at, (id, device, key, path, offset, topics)) in added.into_iter().enumerate() {
        let device_id = device.map(|name| catalogue.device_named(name, "usr_ada").unwrap().id);
        let upload = catalogue
            .add_upload(path, device_id.as_deref(), key, "usr_mo")
            .unwrap();
        catalogue
            .add_recording(
                &NewRecording {
                    id: id.into(),
                    path: path.into(),
                    object: format!("recordings/{id}.mcap"),
                    indexes: (at % 2 == 0).then(|| format!("recordings/{id}.indexes")),
                    size: 1000 * (at as u64 + 1),
                    device_id,
                    key: key.map(str::to_owned),
                    created_at: T0 + at as u64 * S,
                    index: index(T0 + offset * S, 2 + at as u64, topics),
                },
                Some(&upload.token),
                &upload.actor,
            )
            .unwrap();
    }
    catalogue.delete_recording("rec_E", "usr_ann").unwrap();
    catalogue
        .audit("usr_vic", "recording.stream", Some("rec_B"), None)
        .unwrap();
}

/// Everything the catalogue answers after [`fill`], written out, with what differs by
/// nature between two catalogues (IDs made at random, times taken from the clock) left
/// out.
fn observed(catalogue: &Catalogue) -> String {
    let mut out = String::new();
    for device in catalogue.devices().unwrap() {
        writeln!(out, "device {} {}", device.name, device.properties).unwrap();
    }
    let sorts = [
        Sort::CreatedAt,
        Sort::Start,
        Sort::End,
        Sort::Duration,
        Sort::Path,
        Sort::DeviceName,
        Sort::ImportedAt,
    ];
    let filters = [
        RecordingFilter::default(),
        RecordingFilter {
            device: DeviceFilter::Without,
            ..RecordingFilter::default()
        },
        RecordingFilter {
            device: DeviceFilter::Name("rover-2".into()),
            ..RecordingFilter::default()
        },
        RecordingFilter {
            start: Some(T0 + 4 * S),
            end: Some(T0 + 9 * S),
            ..RecordingFilter::default()
        },
        RecordingFilter {
            path: Some("a.mcap".into()),
            ..RecordingFilter::default()
        },
        RecordingFilter {
            topic: Some("/imu".into()),
            limit: 2,
            offset: 1,
            ..RecordingFilter::default()
        },
    ];
    for filter in filters {
        for sort in sorts {
            for descending in [false, true] {
                let listed: Vec<String> = catalogue
                    .recordings(&RecordingFilter {
                        sort,
                        descending,
                        ..filter.clone()
                    })
                    .unwrap()
                    .into_iter()
                    .map(|r| r.id)
                    .collect();
                writeln!(out, "{filter:?} {sort:?} {descending}: {listed:?}").unwrap();
            }
        }
    }
    for asked in ["rec_A", "drive-1", "rec_B", "rec_D", "rec_E", "nothing"] {
        let found = catalogue.recording(asked).unwrap().map(|r| {
            (
                r.id,
                r.key,
                r.path,
                r.object,
                r.indexes,
                r.size,
                r.device.map(|(_, name)| name),
                r.created_at,
                r.start,
                r.end,
                r.message_count,
            )
        });
        writeln!(out, "recording {asked}: {found:?}").unwrap();
    }
    for id in ["rec_A", "rec_B", "rec_C", "rec_D", "rec_E"] {
        writeln!(out, "chunks {id}: {:?}", catalogue.chunks(id).unwrap()).unwrap();
        writeln!(out, "channels {id}: {:?}", catalogue.channels(id).unwrap()).unwrap();
    }
    let topic_filters = [
        TopicFilter::default(),
        TopicFilter {
            recording_id: Some("drive-1".into()),
            ..TopicFilter::default()
        },
        TopicFilter {
            device: DeviceFilter::Without,
            start: Some(T0 + 6 * S),
            ..TopicFilter::default()
        },
    ];
    for filter in topic_filters {
        for with_schemas in [false, true] {
            writeln!(
                out,
                "topics {filter:?} {with_schemas}: {:?}",
                catalogue.topics(&filter, with_schemas).unwrap()
            )
            .unwrap();
        }
    }
    for entry in catalogue.audit_log(0, 100).unwrap() {
        let detail = entry
            .detail
            .map(|d| serde_json::from_str::<serde_json::Value>(&d).unwrap());
        // A device's ID is made at random: its name stands for it.
        let subject = entry
            .subject
            .filter(|s| !s.starts_with("dev_"))
            .unwrap_or_else(|| "a device".into());
        let detail = detail.map(|mut d| {
            if let Some(id) = d.get_mut("deviceId")
                && id.is_string()
            {
                *id = "a device".into();
            }
            d
        });
        writeln!(
            out,
            "audit {} {} {} {subject} {detail:?}",
            entry.id, entry.actor, entry.action
        )
        .unwrap();
    }
    out
}

#[test]
fn every_call_should_answer_the_same_in_postgresql_as_in_sqlite() {
    let Some(postgres) = postgres() else { return };
    let mut sqlite = Catalogue::in_memory().unwrap();
    let mut in_postgres = Catalogue::connect(&postgres.database()).unwrap();

    fill(&mut sqlite);
    fill(&mut in_postgres);

    let expected = observed(&sqlite);
    let found = observed(&in_postgres);
    for (line, (sqlite, in_postgres)) in expected.lines().zip(found.lines()).enumerate() {
        assert_eq!(in_postgres, sqlite, "line {line} differs");
    }
    assert_eq!(found.lines().count(), expected.lines().count());
}

#[test]
fn a_key_taken_should_be_refused_in_postgresql_too() {
    let Some(postgres) = postgres() else { return };
    let mut catalogue = Catalogue::connect(&postgres.database()).unwrap();
    fill(&mut catalogue);

    let again = catalogue.add_upload("x.mcap", None, Some("drive-1"), "usr_mo");

    assert!(again.unwrap_err().to_string().contains("drive-1"));
}

#[test]
fn the_audit_log_should_refuse_to_be_changed_in_postgresql() {
    let Some(postgres) = postgres() else { return };
    let url = postgres.database();
    let mut catalogue = Catalogue::connect(&url).unwrap();
    fill(&mut catalogue);
    let mut client = postgres::Client::connect(&url, postgres::NoTls).unwrap();

    for statement in [
        "UPDATE audit_log SET actor = 'usr_eve'",
        "DELETE FROM audit_log",
        "TRUNCATE audit_log",
    ] {
        let refused = client.batch_execute(statement);
        let said = refused
            .unwrap_err()
            .as_db_error()
            .unwrap()
            .message()
            .to_owned();
        assert!(said.contains("never changed"), "{statement}: {said}");
    }
    // Three devices, five recordings added and one deleted, one streamed.
    assert_eq!(catalogue.audit_log(0, 100).unwrap().len(), 10);
}

#[test]
fn a_catalogue_should_open_again_from_postgresql_with_what_it_held() {
    let Some(postgres) = postgres() else { return };
    let url = postgres.database();
    fill(&mut Catalogue::connect(&url).unwrap());

    let again = Catalogue::connect(&url).unwrap();

    assert_eq!(again.devices().unwrap().len(), 3);
    assert_eq!(
        again.recordings(&RecordingFilter::default()).unwrap().len(),
        4
    );
}

#[test]
fn a_catalogue_should_join_an_audit_log_the_sign_in_service_made_first() {
    let Some(postgres) = postgres() else { return };
    let url = postgres.database();
    let mut client = postgres::Client::connect(&url, postgres::NoTls).unwrap();
    // As `apps/platform-auth/src/audit.ts` makes it, and a sign-in written to it.
    client
        .batch_execute(include_str!(
            "../../../apps/platform-auth/src/audit-log.sql"
        ))
        .unwrap();
    client
        .execute(
            "INSERT INTO audit_log (at, actor, action) VALUES (1, 'usr_ada', 'sign-in')",
            &[],
        )
        .unwrap();

    let mut catalogue = Catalogue::connect(&url).unwrap();
    fill(&mut catalogue);

    let log = catalogue.audit_log(0, 100).unwrap();
    assert_eq!(log[0].action, "sign-in");
    assert_eq!(log[1].action, "device.add");
}

#[test]
fn a_catalogue_newer_than_the_server_should_be_refused() {
    let Some(postgres) = postgres() else { return };
    let url = postgres.database();
    drop(Catalogue::connect(&url).unwrap());
    let mut client = postgres::Client::connect(&url, postgres::NoTls).unwrap();
    client
        .execute("INSERT INTO catalogue_version (version) VALUES (99)", &[])
        .unwrap();

    let refused = Catalogue::connect(&url);

    assert!(refused.unwrap_err().to_string().contains("newer"));
}
