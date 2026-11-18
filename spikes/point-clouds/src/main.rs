//! Spike: what does a stock viam-server send from `GetPointCloud`, how often can it be
//! asked, and how long does a cloud take to decode?
//!
//! Usage: point-clouds <address> <out-dir> <camera>...
//!
//! For each camera: its properties, one cloud saved to `<out-dir>/<camera>.pcd` with
//! its header printed, the calls a second it sustains with one caller and with four,
//! and the time to decode it into positions and colours. Prints one JSON object per
//! camera. The request and response types are written by hand, as in `viam-dial`.

use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use viam_rust_utils::rpc::dial::{DialOptions, ViamChannel};

#[derive(Clone, PartialEq, prost::Message)]
struct GetPointCloudRequest {
    #[prost(string, tag = "1")]
    name: String,
    #[prost(string, tag = "2")]
    mime_type: String,
}

#[derive(Clone, PartialEq, prost::Message)]
struct GetPointCloudResponse {
    #[prost(string, tag = "1")]
    mime_type: String,
    #[prost(bytes = "vec", tag = "2")]
    point_cloud: Vec<u8>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct GetPropertiesRequest {
    #[prost(string, tag = "1")]
    name: String,
}

#[derive(Clone, PartialEq, prost::Message)]
struct GetPropertiesResponse {
    #[prost(bool, tag = "1")]
    supports_pcd: bool,
    #[prost(string, repeated, tag = "4")]
    mime_types: Vec<String>,
    #[prost(string, tag = "7")]
    default_reference_frame: String,
}

const GET_POINT_CLOUD: &str = "/viam.component.camera.v1.CameraService/GetPointCloud";
const GET_PROPERTIES: &str = "/viam.component.camera.v1.CameraService/GetProperties";

async fn unary<Req, Resp>(
    channel: &ViamChannel,
    path: &'static str,
    req: Req,
    limit: Option<usize>,
) -> Result<Resp>
where
    Req: prost::Message + 'static,
    Resp: prost::Message + Default + 'static,
{
    let mut grpc = tonic::client::Grpc::new(channel.clone());
    if let Some(limit) = limit {
        grpc = grpc.max_decoding_message_size(limit);
    }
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

/// A decoded cloud: positions in metres, three floats a point, and colours, three
/// bytes a point, when the cloud has them.
struct Cloud {
    positions: Vec<f32>,
    colours: Option<Vec<u8>>,
}

/// The header lines and where the data starts.
fn header(bytes: &[u8]) -> Result<(Vec<String>, usize)> {
    let mut lines = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let end = bytes[at..]
            .iter()
            .position(|&b| b == b'\n')
            .ok_or_else(|| anyhow!("header never ends"))?;
        let line = std::str::from_utf8(&bytes[at..at + end])?.trim().to_owned();
        at += end + 1;
        let data = line.starts_with("DATA");
        lines.push(line);
        if data {
            return Ok((lines, at));
        }
    }
    bail!("no DATA line")
}

fn decode(bytes: &[u8]) -> Result<Cloud> {
    let (lines, start) = header(bytes)?;
    let field = |name: &str| -> Option<&str> {
        lines
            .iter()
            .find_map(|l| l.strip_prefix(name).map(str::trim))
    };
    let fields: Vec<&str> = field("FIELDS").unwrap_or("").split_whitespace().collect();
    let points: usize = field("POINTS").unwrap_or("0").parse()?;
    if field("DATA") != Some("binary") {
        bail!("not binary: {:?}", field("DATA"));
    }
    let stride = fields.len() * 4;
    let body = &bytes[start..];
    if body.len() < points * stride {
        bail!("short body");
    }
    let has_rgb = fields.len() == 4 && fields[3] == "rgb";
    let mut positions = Vec::with_capacity(points * 3);
    let mut colours = has_rgb.then(|| Vec::with_capacity(points * 3));
    for point in body.chunks_exact(stride).take(points) {
        for i in 0..3 {
            positions.push(f32::from_le_bytes(point[i * 4..i * 4 + 4].try_into()?));
        }
        if let Some(colours) = colours.as_mut() {
            let c = u32::from_le_bytes(point[12..16].try_into()?);
            colours.extend_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8]);
        }
    }
    Ok(Cloud { positions, colours })
}

fn percentile(sorted: &[f64], q: f64) -> f64 {
    let i = ((sorted.len() as f64) * q) as usize;
    sorted[i.min(sorted.len() - 1)]
}

/// Calls a second with `in_flight` callers for `window`, and per-call latency.
async fn rate(
    channel: &ViamChannel,
    camera: &str,
    in_flight: usize,
    window: Duration,
) -> Result<(f64, f64, f64)> {
    let start = Instant::now();
    let mut tasks = Vec::new();
    for _ in 0..in_flight {
        let channel = channel.clone();
        let camera = camera.to_owned();
        tasks.push(tokio::spawn(async move {
            let mut latencies = Vec::new();
            while start.elapsed() < window {
                let t = Instant::now();
                let reply: GetPointCloudResponse = unary(
                    &channel,
                    GET_POINT_CLOUD,
                    GetPointCloudRequest {
                        name: camera.clone(),
                        mime_type: "pointcloud/pcd".to_owned(),
                    },
                    Some(256 << 20),
                )
                .await?;
                std::hint::black_box(reply.point_cloud.len());
                latencies.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            anyhow::Ok(latencies)
        }));
    }
    let mut all = Vec::new();
    for task in tasks {
        all.extend(task.await??);
    }
    let seconds = start.elapsed().as_secs_f64();
    all.sort_by(f64::total_cmp);
    Ok((
        all.len() as f64 / seconds,
        percentile(&all, 0.5),
        percentile(&all, 0.95),
    ))
}

#[tokio::main]
async fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let address = args.next().unwrap_or_else(|| "localhost:18094".to_owned());
    let out = std::path::PathBuf::from(args.next().unwrap_or_else(|| ".".to_owned()));
    let cameras: Vec<String> = args.collect();

    let channel = DialOptions::builder()
        .uri(&address)
        .without_credentials()
        .insecure()
        .disable_mdns()
        .disable_webrtc()
        .connect()
        .await?;

    for camera in cameras {
        let properties: Result<GetPropertiesResponse> = unary(
            &channel,
            GET_PROPERTIES,
            GetPropertiesRequest {
                name: camera.clone(),
            },
            None,
        )
        .await;

        // First with tonic's default limit on a message's size, to see whether it bites.
        let default_limit: Result<GetPointCloudResponse> = unary(
            &channel,
            GET_POINT_CLOUD,
            GetPointCloudRequest {
                name: camera.clone(),
                mime_type: "pointcloud/pcd".to_owned(),
            },
            None,
        )
        .await;

        let t = Instant::now();
        let reply: GetPointCloudResponse = match unary(
            &channel,
            GET_POINT_CLOUD,
            GetPointCloudRequest {
                name: camera.clone(),
                mime_type: "pointcloud/pcd".to_owned(),
            },
            Some(256 << 20),
        )
        .await
        {
            Ok(reply) => reply,
            Err(e) => {
                println!("{{\"camera\":\"{camera}\",\"error\":{:?}}}", format!("{e:#}"));
                continue;
            }
        };
        let first_ms = t.elapsed().as_secs_f64() * 1000.0;
        std::fs::write(out.join(format!("{camera}.pcd")), &reply.point_cloud)?;
        let (lines, start) = header(&reply.point_cloud)?;

        let mut decodes = Vec::new();
        let mut points = 0;
        let mut coloured = false;
        for _ in 0..30 {
            let t = Instant::now();
            let cloud = decode(&reply.point_cloud)?;
            decodes.push(t.elapsed().as_secs_f64() * 1000.0);
            points = cloud.positions.len() / 3;
            coloured = cloud.colours.is_some();
            std::hint::black_box(&cloud);
        }
        decodes.sort_by(f64::total_cmp);

        let (one, one_p50, one_p95) = rate(&channel, &camera, 1, Duration::from_secs(5)).await?;
        let (four, four_p50, four_p95) = rate(&channel, &camera, 4, Duration::from_secs(5)).await?;

        println!(
            "{{\"camera\":\"{camera}\",\"properties\":{:?},\"default_limit\":{:?},\"mime\":{:?},\
\"bytes\":{},\"header_bytes\":{start},\"header\":{:?},\"points\":{points},\"coloured\":{coloured},\
\"first_call_ms\":{first_ms:.1},\"decode_ms_p50\":{:.2},\"decode_ms_min\":{:.2},\
\"one_caller_per_s\":{one:.1},\"one_caller_ms_p50\":{one_p50:.1},\"one_caller_ms_p95\":{one_p95:.1},\
\"four_callers_per_s\":{four:.1},\"four_callers_ms_p50\":{four_p50:.1},\"four_callers_ms_p95\":{four_p95:.1}}}",
            properties
                .map(|p| format!(
                    "supports_pcd={} mime_types={:?} frame={:?}",
                    p.supports_pcd, p.mime_types, p.default_reference_frame
                ))
                .unwrap_or_else(|e| format!("{e:#}")),
            default_limit
                .map(|r| format!("ok, {} bytes", r.point_cloud.len()))
                .unwrap_or_else(|e| format!("{e:#}")),
            reply.mime_type,
            reply.point_cloud.len(),
            lines.join(" | "),
            percentile(&decodes, 0.5),
            decodes[0],
        );
    }
    Ok(())
}
