//! What taking a program's point cloud costs: an `AddEntity` call carrying a cloud as
//! Viam's client sends one (a transform holding binary PCD with colour, in metres),
//! timed from the first byte sent to the reply, over a real socket; then thinning it
//! for a view, as the data link does for each `drawn_points` request.
//!
//! `cargo run --release -p disrupt-draw --example take_bench`

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "a benchmark should fail loudly"
)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use disrupt_draw::Drawings;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// A PCD file of `count` coloured points on a plane, as Viam's `pointcloud.ToBytes` writes one.
fn pcd(count: usize) -> Vec<u8> {
    let mut bytes = format!(
        "VERSION .7\nFIELDS x y z rgb\nSIZE 4 4 4 4\nTYPE F F F I\nCOUNT 1 1 1 1\nWIDTH {count}\n\
         HEIGHT 1\nVIEWPOINT 0 0 0 1 0 0 0\nPOINTS {count}\nDATA binary\n"
    )
    .into_bytes();
    let side = (count as f64).sqrt().ceil() as usize;
    for i in 0..count {
        let x = (i % side) as f32 / side as f32;
        let y = (i / side) as f32 / side as f32;
        for v in [x, y, 0.3 * x * y] {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        bytes.extend_from_slice(&0x00ff_ff00u32.to_le_bytes());
    }
    bytes
}

fn length_delimited(field: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![(field << 3) | 2];
    let mut n = body.len();
    loop {
        let byte = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    }
    out.extend_from_slice(body);
    out
}

/// `AddEntityRequest { transform { reference_frame: "cloud", physical_object { pointcloud { point_cloud } } } }`.
fn add_cloud(count: usize) -> Vec<u8> {
    let cloud = length_delimited(1, &pcd(count));
    let geometry = length_delimited(7, &cloud);
    let mut transform = length_delimited(1, b"cloud");
    transform.extend(length_delimited(3, &geometry));
    length_delimited(1, &transform)
}

async fn send(port: u16, body: &[u8]) -> Duration {
    let started = Instant::now();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let head = format!(
        "POST /draw.v1.DrawService/AddEntity HTTP/1.1\r\nHost: localhost:{port}\r\n\
         Content-Type: application/proto\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    stream.write_all(body).await.unwrap();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).await.unwrap();
    let took = started.elapsed();
    assert!(
        answer.starts_with(b"HTTP/1.1 200"),
        "{}",
        String::from_utf8_lossy(&answer)
    );
    took
}

fn p50(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

#[tokio::main]
async fn main() {
    let drawings = Arc::new(Drawings::default());
    let listeners = disrupt_draw::listen(0).await.expect("a free port");
    let port = disrupt_draw::port_of(&listeners).expect("a port");
    tokio::spawn(disrupt_draw::serve(Arc::clone(&drawings), listeners));

    println!(
        "| Points | Call | Taken, p50 | Thinned to 250,000, p50 | Thinned to 1,000,000, p50 |"
    );
    println!("|---|---|---|---|---|");
    for count in [100_000, 500_000, 1_000_000, 2_000_000] {
        let body = add_cloud(count);
        let mut taken = Vec::new();
        let mut small = Vec::new();
        let mut large = Vec::new();
        for _ in 0..5 {
            taken.push(send(port, &body).await);
            let uuid = drawings.since(None).unwrap().entities[0].uuid.clone();
            let (_, cloud) = drawings.cloud(&uuid).unwrap();
            for (budget, times) in [(250_000, &mut small), (1_000_000, &mut large)] {
                let started = Instant::now();
                let thinned = cloud.thin(budget);
                times.push(started.elapsed());
                assert!(thinned.points.positions.len() <= budget);
            }
            drawings.clear();
        }
        println!(
            "| {count} | {:.1} MB | {:?} | {:?} | {:?} |",
            body.len() as f64 / 1e6,
            p50(taken),
            p50(small),
            p50(large)
        );
    }
}
