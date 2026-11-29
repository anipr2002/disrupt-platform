//! Measures what a large PX4 ULog file costs to open, which reads it through, and to read
//! from:
//!
//! ```sh
//! scripts/agents/slot.sh heavy -- cargo run --release -p disrupt-files --example large_ulog -- <folder> [gigabytes]
//! ```
//!
//! Writes `<folder>/large.ulg` the first time, about `gigabytes` (default 1) on disk: a
//! flight logged at high rates, `sensor_combined` at 1 kHz, `actuator_outputs` at 400 Hz,
//! `vehicle_attitude` at 250 Hz, `vehicle_local_position` at 100 Hz, and a string logged
//! each second. Then times, each the median of five runs with the file in the page cache:
//! opening it; `sensor_combined` over ten seconds and over the whole file, reading ahead
//! and one block at a time; and the latest message on every topic halfway through.
//! Delete the folder afterwards: the file is a gigabyte.

use std::error::Error;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use disrupt_files::{READ_AHEAD, Recording, Topics};

const SECOND: u64 = 1_000_000;
/// Everything is logged on a clock of this many ticks a second, the fastest topic's rate.
const TICKS: u64 = 1_000;
const RUNS: usize = 5;

/// A topic: its subscription's number, its format, how often it is logged, and the bytes
/// of a sample after its time.
const TOPICS: [(u16, &str, u64, usize); 4] = [
    (
        0,
        "sensor_combined:uint64_t timestamp;float[3] gyro_rad;uint32_t gyro_integral_dt;int32_t accelerometer_timestamp_relative;float[3] accelerometer_m_s2;uint32_t accelerometer_integral_dt;uint8_t accelerometer_clipping;uint8_t[3] _padding0;",
        1_000,
        36,
    ),
    (
        1,
        "actuator_outputs:uint64_t timestamp;uint32_t noutputs;float[16] output;uint8_t[4] _padding0;",
        400,
        68,
    ),
    (
        2,
        "vehicle_attitude:uint64_t timestamp;float[4] q;float[4] delta_q_reset;uint8_t quat_reset_counter;uint8_t[7] _padding0;",
        250,
        33,
    ),
    (
        3,
        "vehicle_local_position:uint64_t timestamp;float x;float y;float z;float vx;float vy;float vz;float ax;float ay;float az;float heading;float[24] spare;",
        100,
        136,
    ),
];

fn message(out: &mut impl Write, kind: u8, body: &[u8]) -> std::io::Result<()> {
    out.write_all(&(body.len() as u16).to_le_bytes())?;
    out.write_all(&[kind])?;
    out.write_all(body)
}

fn write(path: &Path, gigabytes: f64) -> Result<(), Box<dyn Error>> {
    let target = (gigabytes * 1e9) as u64;
    let mut out = BufWriter::with_capacity(1 << 20, File::create(path)?);
    out.write_all(b"ULog\x01\x12\x35\x01")?;
    out.write_all(&0u64.to_le_bytes())?;
    for (_, format, _, _) in TOPICS {
        message(&mut out, b'F', format.as_bytes())?;
    }
    for (id, format, _, _) in TOPICS {
        let name = format.split(':').next().ok_or("a name")?;
        let mut body = vec![0];
        body.extend(id.to_le_bytes());
        body.extend(name.as_bytes());
        message(&mut out, b'A', &body)?;
    }
    let mut written = 0u64;
    let mut tick = 0u64;
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    while written < target {
        let time = tick * SECOND / TICKS;
        for (id, _, hz, bytes) in TOPICS {
            if !tick.is_multiple_of(TICKS / hz) {
                continue;
            }
            let mut body = id.to_le_bytes().to_vec();
            body.extend(time.to_le_bytes());
            body.extend((0..bytes).map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                seed as u8
            }));
            message(&mut out, b'D', &body)?;
            written += body.len() as u64 + 3;
        }
        if tick.is_multiple_of(TICKS) {
            let mut body = vec![b'6'];
            body.extend(time.to_le_bytes());
            body.extend(format!("[logger] {} s logged", time / SECOND).as_bytes());
            message(&mut out, b'L', &body)?;
        }
        tick += 1;
    }
    out.flush()?;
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
    let folder = args
        .next()
        .ok_or("usage: large_ulog <folder> [gigabytes]")?;
    let gigabytes: f64 = args.next().map_or(Ok(1.0), |g| g.parse())?;
    let path = Path::new(&folder).join("large.ulg");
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
        "file: {:.2} GB, {} topics, {} messages over {:.0} s",
        size as f64 / 1e9,
        summary.topics().len(),
        summary.message_count.unwrap_or(0),
        (time.end() - time.start()) as f64 / 1e9
    );
    println!(
        "open, reading it through: {} ({:.1} GB/s)",
        ms(open),
        size as f64 / 1e9 / open.as_secs_f64()
    );

    let second = 1_000_000_000;
    let middle = time.start() + (time.end() - time.start()) / 2;
    let reads = [
        (middle, middle + 10 * second, "sensor_combined over 10 s"),
        (
            *time.start(),
            *time.end(),
            "sensor_combined over the whole file",
        ),
    ];
    let topics = Topics::only(["sensor_combined"]);
    for (from, to, what) in reads {
        for (read_ahead, how) in [(READ_AHEAD, "reading ahead"), (0, "one block at a time")] {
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
