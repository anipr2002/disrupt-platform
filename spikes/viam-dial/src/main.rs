//! Spike: can a Rust client talk to a stock viam-server, and how fast can it poll?
//!
//! Dials the same machine twice (plain gRPC, then gRPC-over-WebRTC), lists its
//! resources, and hammers `GetReadings` on one sensor to find the polling ceiling.
//!
//! Usage: viam-dial [address] [sensor-name]      defaults: localhost:8080 sensor1
//!
//! The request/response types are written by hand to keep the spike free of protoc.
//! The real client will generate them from github.com/viamrobotics/api.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use viam_rust_utils::rpc::dial::{DialOptions, ViamChannel};

#[derive(Clone, PartialEq, prost::Message)]
struct Empty {}

#[derive(Clone, PartialEq, prost::Message)]
struct ResourceName {
    #[prost(string, tag = "1")]
    namespace: String,
    #[prost(string, tag = "2")]
    r#type: String,
    #[prost(string, tag = "3")]
    subtype: String,
    #[prost(string, tag = "4")]
    name: String,
}

#[derive(Clone, PartialEq, prost::Message)]
struct ResourceNamesResponse {
    #[prost(message, repeated, tag = "1")]
    resources: Vec<ResourceName>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct GetReadingsRequest {
    #[prost(string, tag = "1")]
    name: String,
}

#[derive(Clone, PartialEq, prost::Message)]
struct GetReadingsResponse {
    #[prost(map = "string, message", tag = "1")]
    readings: HashMap<String, prost_types::Value>,
}

const RESOURCE_NAMES: &str = "/viam.robot.v1.RobotService/ResourceNames";
const GET_READINGS: &str = "/viam.component.sensor.v1.SensorService/GetReadings";

async fn unary<Req, Resp>(channel: &ViamChannel, path: &'static str, req: Req) -> Result<Resp>
where
    Req: prost::Message + 'static,
    Resp: prost::Message + Default + 'static,
{
    let mut grpc = tonic::client::Grpc::new(channel.clone());
    grpc.ready().await.context("channel not ready")?;
    let response = grpc
        .unary(
            tonic::Request::new(req),
            http::uri::PathAndQuery::from_static(path),
            tonic::codec::ProstCodec::default(),
        )
        .await?;
    Ok(response.into_inner())
}

fn percentile(sorted: &[f64], q: f64) -> f64 {
    let i = ((sorted.len() as f64) * q) as usize;
    (sorted[i.min(sorted.len() - 1)] * 1000.0).round() / 1000.0
}

/// Polls `GetReadings` with `in_flight` concurrent callers for `window`.
async fn poll_rate(
    channel: &ViamChannel,
    sensor: &str,
    in_flight: usize,
    window: Duration,
) -> Result<serde_json::Value> {
    let deadline = Instant::now() + window;
    let mut tasks = tokio::task::JoinSet::new();
    for _ in 0..in_flight {
        let channel = channel.clone();
        let sensor = sensor.to_owned();
        tasks.spawn(async move {
            let mut latencies_ms = Vec::new();
            while Instant::now() < deadline {
                let t0 = Instant::now();
                let req = GetReadingsRequest { name: sensor.clone() };
                unary::<_, GetReadingsResponse>(&channel, GET_READINGS, req).await?;
                latencies_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
            }
            Ok::<_, anyhow::Error>(latencies_ms)
        });
    }
    let mut all = Vec::new();
    while let Some(joined) = tasks.join_next().await {
        all.extend(joined??);
    }
    all.sort_by(f64::total_cmp);
    if all.is_empty() {
        return Err(anyhow!("no GetReadings call completed"));
    }
    Ok(serde_json::json!({
        "inFlight": in_flight,
        "calls": all.len(),
        "callsPerSec": (all.len() as f64 / window.as_secs_f64()).round(),
        "latencyMs": { "p50": percentile(&all, 0.5), "p99": percentile(&all, 0.99), "max": percentile(&all, 1.0) },
    }))
}

async fn run(mode: &str, address: &str, sensor: &str) -> Result<serde_json::Value> {
    let builder = DialOptions::builder()
        .uri(address)
        .without_credentials()
        .insecure()
        .disable_mdns();
    let builder = if mode == "direct" { builder.disable_webrtc() } else { builder };

    let t0 = Instant::now();
    let channel = tokio::time::timeout(Duration::from_secs(20), builder.connect())
        .await
        .map_err(|_| anyhow!("dial timed out after 20 s"))??;
    let dial_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let transport = match &channel {
        ViamChannel::WebRTC(_) => "webrtc",
        ViamChannel::Direct(_) | ViamChannel::DirectPreAuthorized(_) => "grpc",
    };

    let names: ResourceNamesResponse = unary(&channel, RESOURCE_NAMES, Empty {}).await?;
    let resources: Vec<String> = names
        .resources
        .iter()
        .map(|r| format!("{}:{}:{}/{}", r.namespace, r.r#type, r.subtype, r.name))
        .collect();

    let first: GetReadingsResponse =
        unary(&channel, GET_READINGS, GetReadingsRequest { name: sensor.to_owned() }).await?;

    let window = Duration::from_secs(3);
    let mut polling = Vec::new();
    for in_flight in [1, 8, 32] {
        polling.push(poll_rate(&channel, sensor, in_flight, window).await?);
    }

    Ok(serde_json::json!({
        "requested": mode,
        "transport": transport,
        "dialMs": dial_ms.round(),
        "resources": resources,
        "readingKeys": first.readings.keys().collect::<Vec<_>>(),
        "polling": polling,
    }))
}

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let address = args.next().unwrap_or_else(|| "localhost:8080".into());
    let sensor = args.next().unwrap_or_else(|| "sensor1".into());

    let mut results = Vec::new();
    for mode in ["direct", "webrtc"] {
        let entry = match run(mode, &address, &sensor).await {
            Ok(value) => value,
            Err(e) => serde_json::json!({ "requested": mode, "error": format!("{e:#}") }),
        };
        eprintln!("{entry}");
        results.push(entry);
    }
    println!("{}", serde_json::json!({ "address": address, "sensor": sensor, "results": results }));
}
