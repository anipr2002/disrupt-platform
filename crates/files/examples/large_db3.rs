//! Measures what a large ROS 2 bag in SQLite costs to open and to read from:
//!
//! ```sh
//! scripts/agents/slot.sh heavy -- cargo run --release -p disrupt-files --example large_db3 -- <folder> [gigabytes]
//! ```
//!
//! Writes `<folder>/large.db3` the first time, about `gigabytes` (default 1) on disk, with
//! the tables rosbag2 for Jazzy makes: a camera of 1 MB pictures at 20 Hz, a lidar of
//! 230 kB at 10 Hz, an IMU of 120 bytes at 400 Hz, and odometry of 700 bytes at 50 Hz, in
//! one transaction. Then times, each the median of five runs with the file in the page
//! cache: opening it; the IMU over ten seconds and over the whole file, reading ahead and
//! one block at a time; the camera over one second; and the latest message on every topic
//! halfway through. Delete the folder afterwards: the file is a gigabyte.

use std::error::Error;
use std::path::Path;
use std::time::{Duration, Instant};

use disrupt_files::{Recording, Topics};
use rusqlite::{Connection, params};

const T0: u64 = 1_700_000_000_000_000_000;
const SECOND: u64 = 1_000_000_000;
/// Everything is received on a clock of this many ticks a second, the IMU's rate.
const TICKS: u64 = 400;
const RUNS: usize = 5;

const TOPICS: [(&str, u64, usize); 4] = [
    ("/camera/image_raw", 20, 1_000_000),
    ("/lidar/points", 10, 230_000),
    ("/imu", 400, 120),
    ("/odom", 50, 700),
];

fn write(path: &Path, gigabytes: f64) -> Result<(), Box<dyn Error>> {
    let target = (gigabytes * 1e9) as u64;
    let mut connection = Connection::open(path)?;
    connection.execute_batch(
        "PRAGMA journal_mode = OFF; PRAGMA synchronous = OFF;
         CREATE TABLE topics(id INTEGER PRIMARY KEY,name TEXT NOT NULL,type TEXT NOT NULL,serialization_format TEXT NOT NULL,offered_qos_profiles TEXT NOT NULL,type_description_hash TEXT NOT NULL);
         CREATE TABLE message_definitions(id INTEGER PRIMARY KEY,topic_type TEXT NOT NULL,encoding TEXT NOT NULL,encoded_message_definition TEXT NOT NULL,type_description_hash TEXT NOT NULL);
         CREATE TABLE messages(id INTEGER PRIMARY KEY,topic_id INTEGER NOT NULL,timestamp INTEGER NOT NULL, data BLOB NOT NULL);
         CREATE INDEX timestamp_idx ON messages (timestamp ASC);",
    )?;
    for (id, (name, _, _)) in TOPICS.iter().enumerate() {
        connection.execute(
            "INSERT INTO topics VALUES (?1, ?2, 'std_msgs/msg/ByteMultiArray', 'cdr', '', '')",
            params![id as i64 + 1, name],
        )?;
    }
    let transaction = connection.transaction()?;
    let mut written = 0u64;
    let mut tick = 0u64;
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    {
        let mut insert = transaction
            .prepare("INSERT INTO messages (topic_id, timestamp, data) VALUES (?1, ?2, ?3)")?;
        while written < target {
            for (id, (_, hz, bytes)) in TOPICS.iter().enumerate() {
                if !tick.is_multiple_of(TICKS / hz) {
                    continue;
                }
                let data: Vec<u8> = (0..*bytes)
                    .map(|_| {
                        seed ^= seed << 13;
                        seed ^= seed >> 7;
                        seed ^= seed << 17;
                        seed as u8
                    })
                    .collect();
                let time = T0 + tick * SECOND / TICKS;
                insert.execute(params![id as i64 + 1, time as i64, data])?;
                written += *bytes as u64;
            }
            tick += 1;
        }
    }
    transaction.commit()?;
    Ok(())
}

/// The median time of `RUNS` runs of `f`, and what the last one returned.
fn median<T>(
    mut f: impl FnMut() -> Result<T, Box<dyn Error>>,
) -> Result<(Duration, T), Box<dyn Error>> {
    let mut times = Vec::new();
    let mut last = None;
    for _ in 0..RUNS {
        let started = Instant::now();
        last = Some(f()?);
        times.push(started.elapsed());
    }
    times.sort();
    Ok((times[RUNS / 2], last.ok_or("no runs")?))
}

fn ms(d: Duration) -> String {
    format!("{:.2} ms", d.as_secs_f64() * 1e3)
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let folder = args.next().ok_or("usage: large_db3 <folder> [gigabytes]")?;
    let gigabytes: f64 = args.next().map_or(Ok(1.0), |g| g.parse())?;
    let path = Path::new(&folder).join("large.db3");
    if !path.exists() {
        std::fs::create_dir_all(&folder)?;
        let started = Instant::now();
        write(&path, gigabytes)?;
        println!(
            "wrote {} in {:.1} s",
            path.display(),
            started.elapsed().as_secs_f64()
        );
    }
    let size = std::fs::metadata(&path)?.len();
    let (open, recording) = median(|| Ok(Recording::open(&path)?))?;
    let summary = recording.summary();
    let time = summary.time.clone().ok_or("no messages")?;
    println!(
        "file: {:.2} GB, {} topics over {:.0} s",
        size as f64 / 1e9,
        summary.topics().len(),
        (time.end() - time.start()) as f64 / 1e9
    );
    println!("open, listing topics and time range: {}", ms(open));

    let middle = time.start() + (time.end() - time.start()) / 2;
    let reads = [
        ("/imu", middle, middle + 10 * SECOND, "/imu over 10 s"),
        (
            "/imu",
            *time.start(),
            *time.end(),
            "/imu over the whole file",
        ),
        (
            "/camera/image_raw",
            middle,
            middle + SECOND,
            "/camera/image_raw over 1 s",
        ),
    ];
    for (topic, from, to, what) in reads {
        let topics = Topics::only([topic]);
        for (read_ahead, how) in [
            (disrupt_files::READ_AHEAD, "reading ahead"),
            (0, "one block at a time"),
        ] {
            let (took, (count, bytes)) = median(|| {
                let mut count = 0u64;
                let mut bytes = 0u64;
                for message in recording
                    .messages(&topics, from..=to)
                    .read_ahead(read_ahead)
                {
                    count += 1;
                    bytes += message?.data.len() as u64;
                }
                Ok((count, bytes))
            })?;
            println!(
                "{what}, {how}: {count} messages, {:.1} MB, in {}",
                bytes as f64 / 1e6,
                ms(took)
            );
        }
    }
    let (took, latest) = median(|| Ok(recording.latest(&Topics::All, middle)?))?;
    println!(
        "latest on every topic halfway through: {} messages in {}",
        latest.len(),
        ms(took)
    );
    Ok(())
}
