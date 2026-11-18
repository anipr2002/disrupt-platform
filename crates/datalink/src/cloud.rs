//! The binary message that carries one point cloud, thinned for a view, to a renderer.
//!
//! Decoded by `apps/desktop/src/lib/datalink/cloud.ts`; change both together, and
//! change the magic number when the layout changes. Everything is little endian, and
//! the positions start on a four-byte boundary so a renderer can view them as a
//! `Float32Array` on the message itself, and hand them to the GPU without copying:
//!
//! | Offset | Size | What |
//! |---|---|---|
//! | 0 | 4 | magic, `DCL1` |
//! | 4 | 4 | the request's id |
//! | 8 | 8 | when the cloud was taken, nanoseconds since 1970, signed |
//! | 16 | 4 | N, the points sent |
//! | 20 | 4 | the points the cloud had before it was thinned |
//! | 24 | 4 | the edge of the voxels each point stands for, metres, `f32`; 0 when none was left out |
//! | 28 | 4 | flags: 1 when colours follow the positions |
//! | 32 | 12 N | x, y and z of each point, metres, `f32` |
//! | after them | 3 N | red, green and blue of each point, a byte each, when flagged |

use std::sync::Arc;

use disrupt_engine::cloud::{Cloud, MOST_POINTS, Thinned};
use disrupt_machine::Connector;
use disrupt_recorder::Replay;

use crate::protocol::Link;

/// The first four bytes of a cloud message: `DCL1`.
pub(crate) const CLOUD_MAGIC: u32 = u32::from_le_bytes(*b"DCL1");

/// The size of the header before the positions.
pub(crate) const CLOUD_HEADER_LEN: usize = 32;

/// The flag saying colours follow the positions.
const COLOURED: u32 = 1;

/// One cloud message, answering request `id`, for a cloud taken at `t_ns`.
pub(crate) fn encode_cloud(id: u32, t_ns: i64, thinned: &Thinned) -> Vec<u8> {
    let points = &thinned.points;
    let count = points.positions.len();
    let colour_bytes = if points.colours.is_some() { 3 } else { 0 };
    let mut out = Vec::with_capacity(CLOUD_HEADER_LEN + count * (12 + colour_bytes));
    // A view is given at most a million points, far inside 32 bits.
    let as_u32 = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    out.extend_from_slice(&CLOUD_MAGIC.to_le_bytes());
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&t_ns.to_le_bytes());
    out.extend_from_slice(&as_u32(count).to_le_bytes());
    out.extend_from_slice(&as_u32(thinned.of).to_le_bytes());
    out.extend_from_slice(&thinned.voxel_m.to_le_bytes());
    let flags = if points.colours.is_some() {
        COLOURED
    } else {
        0
    };
    out.extend_from_slice(&flags.to_le_bytes());
    for position in &points.positions {
        for v in position {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    if let Some(colours) = &points.colours {
        out.extend(colours.iter().flatten());
    }
    out
}

/// The points a view asking for `points` is given: no more than any view can show.
pub(crate) fn budget(points: usize) -> usize {
    points.min(MOST_POINTS)
}

/// `cloud`, taken at `t_ns`, thinned to `points` and encoded on a blocking thread,
/// since a cloud can hold a million points.
pub(crate) async fn thinned(
    id: u32,
    t_ns: i64,
    cloud: Arc<Cloud>,
    points: usize,
) -> Result<Vec<u8>, String> {
    tokio::task::spawn_blocking(move || encode_cloud(id, t_ns, &cloud.thin(budget(points))))
        .await
        .map_err(|_| "thinning the point cloud failed".to_owned())
}

/// A new cloud from the live machine's `camera`. The copy the machine connection
/// keeps of it, when it keeps one, is recorded.
pub(crate) async fn taken(
    link: &Link,
    id: u32,
    camera: &str,
    points: usize,
) -> Result<Vec<u8>, String> {
    let taken = link
        .connector
        .cloud(camera)
        .await
        .map_err(|e| e.to_string())?;
    if let Some(kept) = &taken.kept {
        link.recordings.cloud(camera, taken.t_ns, kept);
    }
    thinned(id, taken.t_ns, taken.cloud, points).await
}

/// The newest cloud `camera` took by `at_ns` that the machine connection still keeps.
pub(crate) async fn kept(
    connector: &Connector,
    id: u32,
    camera: &str,
    at_ns: &str,
    points: usize,
) -> Result<Vec<u8>, String> {
    let at_ns: i64 = at_ns
        .parse()
        .map_err(|_| "at_ns must be an integer in a string".to_owned())?;
    let (t_ns, cloud) = connector.cloud_at(camera, at_ns).ok_or_else(|| {
        format!(
            "no point cloud {camera} took by then is kept: clouds are kept while a camera's cloud is shown"
        )
    })?;
    thinned(id, t_ns, cloud, points).await
}

/// The newest cloud `camera` took by `at_ns` in a recording, or by its end.
pub(crate) async fn replayed(
    replay: Arc<Replay>,
    id: u32,
    camera: String,
    at_ns: Option<String>,
    points: usize,
) -> Result<Vec<u8>, String> {
    let at_ns = match at_ns {
        None => replay.span().map_or(0, |(_, end)| end),
        Some(raw) => raw
            .parse()
            .map_err(|_| "at_ns must be an integer in a string".to_owned())?,
    };
    let name = camera.clone();
    let found = tokio::task::spawn_blocking(move || replay.cloud(&camera, at_ns))
        .await
        .map_err(|_| "reading the point cloud failed".to_owned())?
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("{name} had taken no point cloud by then"))?;
    thinned(id, found.t_ns, Arc::new(found.cloud), points).await
}

#[cfg(test)]
mod tests {
    use disrupt_engine::cloud::Points;

    use super::*;

    fn two_points(colours: bool) -> Thinned {
        Thinned {
            points: Points {
                positions: vec![[0.5, -1.0, 2.0], [3.0, 4.0, 5.0]],
                colours: colours.then(|| vec![[255, 128, 1], [0, 0, 7]]),
            },
            voxel_m: 0.25,
            of: 1_000,
        }
    }

    fn u32_at(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4 bytes"))
    }

    fn f32_at(bytes: &[u8], at: usize) -> f32 {
        f32::from_le_bytes(bytes[at..at + 4].try_into().expect("4 bytes"))
    }

    #[test]
    fn encode_cloud_should_say_how_many_points_it_sends_and_the_cloud_had() {
        let bytes = encode_cloud(3, 0, &two_points(true));

        assert_eq!(
            (
                u32_at(&bytes, 0),
                u32_at(&bytes, 4),
                u32_at(&bytes, 16),
                u32_at(&bytes, 20)
            ),
            (CLOUD_MAGIC, 3, 2, 1_000)
        );
    }

    #[test]
    fn encode_cloud_should_put_the_positions_after_the_header() {
        let bytes = encode_cloud(3, 0, &two_points(true));

        let positions: Vec<f32> = (0..6)
            .map(|i| f32_at(&bytes, CLOUD_HEADER_LEN + 4 * i))
            .collect();

        assert_eq!(positions, [0.5, -1.0, 2.0, 3.0, 4.0, 5.0]);
    }

    #[test]
    fn encode_cloud_should_end_with_the_colours() {
        let bytes = encode_cloud(3, 0, &two_points(true));

        assert_eq!(
            (u32_at(&bytes, 28), &bytes[CLOUD_HEADER_LEN + 24..]),
            (1, &[255, 128, 1, 0, 0, 7][..])
        );
    }

    #[test]
    fn encode_cloud_should_say_when_there_are_no_colours() {
        let bytes = encode_cloud(3, 0, &two_points(false));

        assert_eq!(
            (u32_at(&bytes, 28), bytes.len()),
            (0, CLOUD_HEADER_LEN + 24)
        );
    }

    #[test]
    fn encode_cloud_should_say_how_large_its_voxels_were() {
        let bytes = encode_cloud(3, 0, &two_points(true));

        assert_eq!(f32_at(&bytes, 24), 0.25);
    }

    #[test]
    fn budget_should_be_no_more_than_any_view_can_show() {
        assert_eq!(
            (budget(1_000), budget(MOST_POINTS * 5)),
            (1_000, MOST_POINTS)
        );
    }

    #[tokio::test]
    async fn thinned_should_send_at_most_the_points_asked_for() {
        let positions = (0..1_000)
            .map(|i| [(i % 10) as f32, (i / 10 % 10) as f32, (i / 100) as f32])
            .collect();
        let cloud = Arc::new(
            Cloud::new(Points {
                positions,
                colours: None,
            })
            .expect("no colours to pair"),
        );

        let bytes = thinned(4, 77, cloud, 100).await.expect("thins");

        let sent = u32_at(&bytes, 16);
        assert!(sent <= 100 && sent > 50, "{sent} sent");
        assert_eq!(
            (
                i64::from_le_bytes(bytes[8..16].try_into().expect("8 bytes")),
                u32_at(&bytes, 20)
            ),
            (77, 1_000)
        );
    }

    /// The bytes in `fixtures/cloud.bin` are what the renderer's decoder is tested
    /// against. After a deliberate change to the layout, regenerate them with
    /// `UPDATE_FIXTURES=1 cargo test -p disrupt-datalink fixture`, and update the
    /// decoder and its expectations in the same change.
    #[test]
    fn encode_cloud_should_match_the_fixture_shared_with_the_decoder() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/cloud.bin");
        let bytes = encode_cloud(7, 1_763_000_000_123_456_789, &two_points(true));
        if std::env::var_os("UPDATE_FIXTURES").is_some() {
            std::fs::write(path, &bytes).expect("the fixture can be written");
        }

        let stored = std::fs::read(path).expect("the fixture exists");

        assert_eq!(bytes, stored);
    }
}
