//! Cameras in 3D, as Foxglove's 3D panel draws them: a calibration
//! (`sensor_msgs/CameraInfo` from ROS 1 or 2, `foxglove.CameraCalibration`) as the lines of
//! its frustum, and a camera's picture on the surface its calibration places it on.
//!
//! The camera model is the pinhole Foxglove's panel uses (and ROS's `image_geometry`
//! before it): a pixel is turned into a direction through `K`, with the lens's distortion
//! taken out by five rounds of the iteration OpenCV's `undistortPoints` makes, for the
//! `plumb_bob` model (five coefficients) and `rational_polynomial` (eight). A fisheye lens,
//! `kannala_brandt` or ROS's name for the same model, `equidistant` (OpenCV's `fisheye`:
//! `k1`–`k4`), is undone as OpenCV's `fisheye::undistortPoints` does, by Newton's method on
//! the angle from the axis; it sees past 90°, where a pixel has a ray but no place on a
//! plane ahead, so there it stays on its ray. Each pixel is then put `distance` metres out, along its ray (`planarProjectionFactor` 0, the default:
//! the picture lies on a sphere round the camera) or on the plane that far in front
//! (`planarProjectionFactor` 1), or between the two. The frame is the optical one: x
//! right, y down, z out of the lens.
//!
//! What it refuses is what Foxglove's model refuses: a size of zero, a distortion model
//! other than those, `K`, `R` or `P` of the wrong length, a focal length of zero in `P`,
//! and binning or a region of interest, which it cannot place. Foxglove also reads Project
//! Aria's `fisheye62`; it is refused here, with its name, until the order Foxglove reads
//! its coefficients in is known.

use disrupt_clouds::Time;
use disrupt_decode::Value;

use crate::SceneError;
use crate::drawing::{Group, LineKind, Lines, Picture, Rgba, VertexColours};
use crate::read::{count, field, items, malformed, text, time};

/// How many cells across and down the mesh a picture is stretched over. Foxglove uses
/// 100 × 100; a lens bent so far that 24 cells show its curve as facets is rare, and the
/// mesh is sent with every picture.
pub const PICTURE_CELLS: u32 = 24;

/// The segments each edge of a frustum's far end is drawn in, as Foxglove draws it, so a
/// lens's distortion shows as a curve.
const EDGE_STEPS: usize = 10;

/// Whether a schema is a camera's calibration.
pub fn is_calibration(schema: &str) -> bool {
    matches!(
        schema,
        "sensor_msgs/CameraInfo"
            | "sensor_msgs/msg/CameraInfo"
            | "foxglove.CameraCalibration"
            | "foxglove_msgs/CameraCalibration"
            | "foxglove_msgs/msg/CameraCalibration"
    )
}

/// Whether a schema is a picture the 3D panel can place by a calibration: what Foxglove's
/// Image panel reads, less compressed video.
pub fn is_picture(schema: &str) -> bool {
    matches!(
        schema,
        "sensor_msgs/Image"
            | "sensor_msgs/msg/Image"
            | "sensor_msgs/CompressedImage"
            | "sensor_msgs/msg/CompressedImage"
            | "foxglove.RawImage"
            | "foxglove_msgs/RawImage"
            | "foxglove_msgs/msg/RawImage"
            | "foxglove.CompressedImage"
            | "foxglove_msgs/CompressedImage"
            | "foxglove_msgs/msg/CompressedImage"
    )
}

/// A camera's calibration, as either message carries it.
#[derive(Debug, Clone, PartialEq)]
pub struct Calibration {
    /// The camera's optical frame.
    pub frame_id: String,
    /// When it was taken.
    pub stamp: Time,
    /// The picture's size, in pixels.
    pub width: u32,
    /// The picture's height, in pixels.
    pub height: u32,
    /// `plumb_bob`, `rational_polynomial`, `kannala_brandt`, `equidistant`, or empty for
    /// none.
    pub distortion_model: String,
    /// The distortion coefficients, as many as were sent.
    pub d: Vec<f64>,
    /// The camera matrix, row by row; empty when not sent.
    pub k: Vec<f64>,
    /// The rectification rotation, row by row; empty when not sent.
    pub r: Vec<f64>,
    /// The projection matrix, row by row.
    pub p: Vec<f64>,
    /// Binning across and down; 0 and 1 both mean none.
    pub binning: [u64; 2],
    /// Where the region of interest starts, across and down.
    pub roi_offset: [u64; 2],
}

/// The numbers of an array field, under its ROS 1 or Foxglove name (`K`) or its ROS 2 one
/// (`k`).
fn matrix(message: &Value, upper: &str) -> Result<Vec<f64>, SceneError> {
    let lower = upper.to_ascii_lowercase();
    let name = if field(message, upper).is_some() {
        upper
    } else {
        lower.as_str()
    };
    items(message, name)?
        .iter()
        .map(|v| {
            v.as_f64()
                .ok_or_else(|| malformed(name, "holds something that is not a number"))
        })
        .collect()
}

impl Calibration {
    /// Reads a `sensor_msgs/CameraInfo` (ROS 1's `D`, `K`, `R`, `P` or ROS 2's `d`, `k`,
    /// `r`, `p`) or a `foxglove.CameraCalibration`.
    pub fn from_message(message: &Value) -> Result<Self, SceneError> {
        let (frame_id, stamp) = match field(message, "header") {
            Some(header) => (
                text(header, "frame_id")?.to_string(),
                time(header.get("stamp"), "header.stamp")?,
            ),
            None => (
                text(message, "frame_id")?.to_string(),
                time(message.get("timestamp"), "timestamp")?,
            ),
        };
        let size = |name: &str| -> Result<u32, SceneError> {
            u32::try_from(count(message, name)?).map_err(|_| malformed(name, "is too large"))
        };
        let (binning, roi_offset) = match field(message, "roi") {
            Some(roi) => (
                [count(message, "binning_x")?, count(message, "binning_y")?],
                [count(roi, "x_offset")?, count(roi, "y_offset")?],
            ),
            None => (
                [count(message, "binning_x")?, count(message, "binning_y")?],
                [0, 0],
            ),
        };
        Ok(Self {
            frame_id,
            stamp,
            width: size("width")?,
            height: size("height")?,
            distortion_model: text(message, "distortion_model")?.to_string(),
            d: matrix(message, "D")?,
            k: matrix(message, "K")?,
            r: matrix(message, "R")?,
            p: matrix(message, "P")?,
            binning,
            roi_offset,
        })
    }
}

/// Where a picture is put: how far out, and how flat.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Projection {
    /// Metres from the camera: Foxglove's `distance`, 1 by default.
    pub distance: f64,
    /// 0 puts each pixel `distance` along its ray, 1 on the plane `distance` ahead, and
    /// between blends the two: Foxglove's `planarProjectionFactor`, 0 by default.
    pub planar: f64,
}

impl Default for Projection {
    fn default() -> Self {
        Self {
            distance: 1.0,
            planar: 0.0,
        }
    }
}

/// A pinhole camera with its lens's distortion, from a calibration.
#[derive(Debug, Clone, PartialEq)]
pub struct CameraModel {
    width: u32,
    height: u32,
    fx: f64,
    fy: f64,
    cx: f64,
    cy: f64,
    /// `k1 k2 p1 p2 k3 k4 k5 k6` for a pinhole lens, `k1 k2 k3 k4` for a fisheye; zeros
    /// where fewer were sent.
    d: [f64; 8],
    fisheye: bool,
}

/// The distortion models read, and whether each is a fisheye's.
const MODELS: [(&str, bool); 4] = [
    ("plumb_bob", false),
    ("rational_polynomial", false),
    ("kannala_brandt", true),
    ("equidistant", true),
];

impl CameraModel {
    /// The model of a calibration, or why it has none.
    pub fn new(calibration: &Calibration) -> Result<Self, SceneError> {
        let c = calibration;
        if c.width == 0 || c.height == 0 {
            return Err(SceneError::Invalid(format!(
                "the calibration's picture is {}×{} pixels",
                c.width, c.height
            )));
        }
        let model = c.distortion_model.as_str();
        let fisheye = match MODELS.iter().find(|(name, _)| *name == model) {
            Some((_, fisheye)) => *fisheye,
            None if model.is_empty() => false,
            None => {
                return Err(SceneError::Invalid(format!(
                    "the distortion model \"{model}\" is not read yet; plumb_bob, \
                     rational_polynomial, kannala_brandt and equidistant are"
                )));
            }
        };
        for (name, values, lengths) in [
            ("K", &c.k, &[0usize, 9][..]),
            ("R", &c.r, &[0, 9][..]),
            ("P", &c.p, &[12][..]),
        ] {
            if !lengths.contains(&values.len()) {
                return Err(malformed(
                    name,
                    &format!(
                        "holds {} numbers, not {}",
                        values.len(),
                        lengths[lengths.len() - 1]
                    ),
                ));
            }
        }
        if c.p[0] == 0.0 || c.p[5] == 0.0 {
            return Err(SceneError::Invalid(format!(
                "the calibration's focal length is zero (fx {}, fy {})",
                c.p[0], c.p[5]
            )));
        }
        if c.binning.iter().any(|b| *b > 1) || c.roi_offset.iter().any(|o| *o != 0) {
            return Err(SceneError::Invalid(
                "a calibration with binning or a region of interest cannot be placed".into(),
            ));
        }
        let k: [f64; 9] =
            c.k.as_slice()
                .try_into()
                .unwrap_or([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
        let mut d = [0.0; 8];
        for (to, from) in d.iter_mut().zip(&c.d) {
            *to = *from;
        }
        Ok(Self {
            width: c.width,
            height: c.height,
            fx: k[0],
            fy: k[4],
            cx: k[2],
            cy: k[5],
            d,
            fisheye,
        })
    }

    /// The picture's size the model was made for.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Where a pixel lies on the plane one metre in front of the camera, with the lens's
    /// bending taken out. A fisheye's pixel at or past 90° from the axis meets no such
    /// plane, and is given its ray instead.
    pub fn plane(&self, u: f64, v: f64) -> [f64; 3] {
        let (x0, y0) = ((u - self.cx) / self.fx, (v - self.cy) / self.fy);
        if !self.fisheye {
            let (x, y) = self.undistort(x0, y0);
            return [x, y, 1.0];
        }
        let [x, y, z] = self.fisheye_ray(x0, y0);
        if z <= 1e-9 {
            [x, y, z]
        } else {
            [x / z, y / z, 1.0]
        }
    }

    /// The unit direction a pixel looks along.
    pub fn ray(&self, u: f64, v: f64) -> [f64; 3] {
        let (x0, y0) = ((u - self.cx) / self.fx, (v - self.cy) / self.fy);
        if self.fisheye {
            return self.fisheye_ray(x0, y0);
        }
        let (x, y) = self.undistort(x0, y0);
        let norm = (x * x + y * y + 1.0).sqrt();
        [x / norm, y / norm, 1.0 / norm]
    }

    /// The unit direction of a point on a fisheye's distorted plane. Its distance from
    /// the centre is the angle `θd` the lens shows for the true angle θ from the axis,
    /// `θd = θ (1 + k1 θ² + k2 θ⁴ + k3 θ⁶ + k4 θ⁸)`, solved for θ by Newton's method as
    /// OpenCV's `fisheye::undistortPoints` solves it, but run until the step is lost in
    /// rounding and kept between 0 and 180°, so a lens that sees past 90° keeps its rays.
    fn fisheye_ray(&self, x0: f64, y0: f64) -> [f64; 3] {
        let [k1, k2, k3, k4, ..] = self.d;
        let theta_d = (x0 * x0 + y0 * y0).sqrt();
        if theta_d == 0.0 {
            return [0.0, 0.0, 1.0];
        }
        let mut theta = theta_d.min(std::f64::consts::PI);
        for _ in 0..20 {
            let t2 = theta * theta;
            let (t4, t6, t8) = (t2 * t2, t2 * t2 * t2, t2 * t2 * t2 * t2);
            let slope = 1.0 + 3.0 * k1 * t2 + 5.0 * k2 * t4 + 7.0 * k3 * t6 + 9.0 * k4 * t8;
            if slope <= 0.0 {
                // The lens's curve has turned back: no angle further out shows nearer.
                break;
            }
            let step = (theta * (1.0 + k1 * t2 + k2 * t4 + k3 * t6 + k4 * t8) - theta_d) / slope;
            theta = (theta - step).clamp(0.0, std::f64::consts::PI);
            if step.abs() < 1e-14 {
                break;
            }
        }
        let across = theta.sin() / theta_d;
        [x0 * across, y0 * across, theta.cos()]
    }

    /// Where a pixel is put by `projection`.
    pub fn place(&self, u: f64, v: f64, projection: &Projection) -> [f64; 3] {
        let t = projection.planar;
        let point = if t == 0.0 {
            self.ray(u, v)
        } else if t == 1.0 {
            self.plane(u, v)
        } else {
            let ray = self.ray(u, v);
            let plane = self.plane(u, v);
            [0, 1, 2].map(|i| ray[i] + (plane[i] - ray[i]) * t)
        };
        point.map(|c| c * projection.distance)
    }

    /// A point on the distorted plane one metre out, with the distortion taken out: five
    /// rounds of OpenCV's iteration, one when the lens bends nothing that iterating helps.
    fn undistort(&self, x0: f64, y0: f64) -> (f64, f64) {
        let [k1, k2, p1, p2, k3, k4, k5, k6] = self.d;
        let rounds = if [k1, k2, p1, p2, k3].iter().any(|k| *k != 0.0) {
            5
        } else {
            1
        };
        let (mut x, mut y) = (x0, y0);
        for _ in 0..rounds {
            let r2 = x * x + y * y;
            let r4 = r2 * r2;
            let r6 = r4 * r2;
            let icdist = (1.0 + k4 * r2 + k5 * r4 + k6 * r6) / (1.0 + k1 * r2 + k2 * r4 + k3 * r6);
            let dx = 2.0 * p1 * x * y + p2 * (r2 + 2.0 * x * x);
            let dy = p1 * (r2 + 2.0 * y * y) + 2.0 * p2 * x * y;
            x = (x0 - dx) * icdist;
            y = (y0 - dy) * icdist;
        }
        (x, y)
    }
}

/// A calibration's frustum: lines from the camera to its picture's four corners, and
/// round the picture's edge, each edge in ten steps so a lens's curve shows, `width`
/// metres wide, as Foxglove draws a `CameraInfo` topic.
pub fn frustum(
    calibration: &Calibration,
    model: &CameraModel,
    projection: &Projection,
    width: f32,
    colour: Rgba,
) -> Group {
    let (w, h) = (f64::from(model.width), f64::from(model.height));
    let at = |u: f64, v: f64| model.place(u, v, projection).map(|c| c as f32);
    let (tl, tr, bl, br) = (at(0.0, 0.0), at(w, 0.0), at(0.0, h), at(w, h));
    let origin = [0.0f32; 3];
    let mut points: Vec<[f32; 3]> = vec![origin, tl, origin, tr, origin, br, origin, bl];
    let mut edge = |from: [f32; 3], to: [f32; 3], along: &dyn Fn(f64) -> (f64, f64)| {
        points.push(from);
        for i in 1..EDGE_STEPS {
            let (u, v) = along(i as f64 / EDGE_STEPS as f64);
            let p = at(u, v);
            points.push(p);
            points.push(p);
        }
        points.push(to);
    };
    edge(tl, tr, &|t| (t * w, 0.0));
    edge(bl, br, &|t| (t * w, h));
    edge(tl, bl, &|t| (0.0, t * h));
    edge(tr, br, &|t| (w, t * h));
    let mut group = Group::new(calibration.frame_id.clone(), calibration.stamp);
    group.frame_locked = true;
    group.lines.push(Lines {
        kind: LineKind::List,
        owner: 0,
        width,
        scale_invariant: false,
        positions: points.into_iter().flatten().collect(),
        colours: VertexColours::One(colour),
    });
    group
}

/// A camera's picture on the surface its calibration places it on, `PICTURE_CELLS` cells
/// each way, tinted by `tint`. The picture may be smaller than the calibration says, as
/// when it was scaled down to send: it covers the whole surface all the same.
pub fn picture(
    calibration: &Calibration,
    model: &CameraModel,
    projection: &Projection,
    (width, height, pixels): (u32, u32, Vec<u8>),
    tint: Rgba,
    stamp: Time,
) -> Group {
    let (w, h) = (f64::from(model.width), f64::from(model.height));
    let cells = PICTURE_CELLS;
    let mut positions = Vec::with_capacity(((cells + 1) * (cells + 1) * 3) as usize);
    for j in 0..=cells {
        for i in 0..=cells {
            let u = f64::from(i) / f64::from(cells) * w;
            let v = f64::from(j) / f64::from(cells) * h;
            positions.extend(model.place(u, v, projection).map(|c| c as f32));
        }
    }
    let mut group = Group::new(calibration.frame_id.clone(), stamp);
    group.frame_locked = true;
    group.pictures.push(Picture {
        owner: 0,
        width,
        height,
        columns: cells,
        rows: cells,
        tint,
        positions,
        pixels,
    });
    group
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A calibration of a 640 × 480 camera with `fov` degrees across, as Foxglove's and
    /// image_geometry's tests make one.
    fn camera(fov: f64, model: &str, d: &[f64]) -> Calibration {
        let fx = 640.0 / (2.0 * (fov.to_radians() / 2.0).tan());
        Calibration {
            frame_id: "camera".into(),
            stamp: Time { sec: 1, nsec: 0 },
            width: 640,
            height: 480,
            distortion_model: model.into(),
            d: d.to_vec(),
            k: vec![fx, 0.0, 320.0, 0.0, fx, 240.0, 0.0, 0.0, 1.0],
            r: vec![1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
            p: vec![fx, 0.0, 320.0, 0.0, 0.0, fx, 240.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            binning: [0, 0],
            roi_offset: [0, 0],
        }
    }

    const PLUMB_BOB: [f64; 5] = [
        -0.363528858080088,
        0.161_170_377_339_868_6,
        -8.110_958_500_753_883e-5,
        -0.000_447_767_122_984_478_4,
        0.0,
    ];

    const RATIONAL: [f64; 8] = [
        0.023768356069922447,
        -0.31508326530456543,
        -0.000028460506655392237,
        -0.000457515794551,
        -0.01789267733693123,
        0.4375666677951813,
        -0.39708587527275085,
        -0.10816607624292374,
    ];

    fn close(a: [f64; 3], b: [f64; 3]) {
        for i in 0..3 {
            assert!((a[i] - b[i]).abs() < 1e-9, "{a:?} is not {b:?}");
        }
    }

    #[test]
    fn plane_should_match_image_geometry_with_no_distortion() {
        let model = CameraModel::new(&camera(90.0, "", &[])).expect("model");

        close(model.plane(320.0, 240.0), [0.0, 0.0, 1.0]);
        close(model.plane(100.0, 100.0), [-0.6875, -0.4375, 1.0]);
    }

    #[test]
    fn ray_should_match_image_geometry_with_no_distortion() {
        let model = CameraModel::new(&camera(90.0, "", &[])).expect("model");
        close(
            model.ray(100.0, 100.0),
            [
                -0.5329517414226601,
                -0.33915110817805644,
                0.7752025329784149,
            ],
        );

        let model = CameraModel::new(&camera(60.0, "", &[])).expect("model");
        close(
            model.ray(0.0, 0.0),
            [-0.4681645887845223, -0.3511234415883917, 0.8108848540793832],
        );
    }

    /// The reference points are OpenCV 4.12's `undistortPoints` with its default five
    /// rounds, of pixels (100, 100), (0, 0) and (640, 480) of a 60° camera.
    #[test]
    fn plane_should_take_out_plumb_bob_distortion_as_opencv_does() {
        let model = CameraModel::new(&camera(60.0, "plumb_bob", &PLUMB_BOB)).expect("model");

        close(
            model.plane(100.0, 100.0),
            [-0.43331880649601356, -0.27580705243169007, 1.0],
        );
        close(
            model.plane(0.0, 0.0),
            [-0.7080785492835512, -0.5313036845778806, 1.0],
        );
        close(
            model.plane(640.0, 480.0),
            [0.7107038537964757, 0.5327808683339639, 1.0],
        );
    }

    #[test]
    fn plane_should_take_out_rational_polynomial_distortion_as_opencv_does() {
        let model =
            CameraModel::new(&camera(60.0, "rational_polynomial", &RATIONAL)).expect("model");

        close(
            model.plane(100.0, 100.0),
            [-0.43860985358651267, -0.27919384171071354, 1.0],
        );
        close(
            model.plane(0.0, 0.0),
            [-0.7590687978039821, -0.5696715647937922, 1.0],
        );
    }

    /// `k1`–`k4` of a fisheye lens, as OpenCV's `fisheye::calibrate` gives them.
    const FISHEYE: [f64; 4] = [-0.0347, 0.0058, -0.0021, 0.00031];

    /// The reference points are OpenCV 4.12's `fisheye::undistortPoints` (ten rounds, to
    /// 1e-8) of a 120° camera, from (320, 240) out to (100, 100), 86.5° off the axis;
    /// `fisheye::distortPoints` gives each pixel back.
    #[test]
    fn plane_should_take_out_kannala_brandt_distortion_as_opencv_fisheye_does() {
        for name in ["kannala_brandt", "equidistant"] {
            let model = CameraModel::new(&camera(120.0, name, &FISHEYE)).expect("model");

            close(model.plane(320.0, 240.0), [0.0, 0.0, 1.0]);
            close(
                model.plane(500.0, 300.0),
                [1.7069231697083864, 0.5689743899027954, 1.0],
            );
            close(
                model.plane(200.0, 160.0),
                [-0.851070391071533, -0.5673802607143554, 1.0],
            );
            close(
                model.plane(420.0, 400.0),
                [0.9395370596608845, 1.5032592954574155, 1.0],
            );
            close(
                model.plane(310.0, 90.0),
                [-0.07301020639463604, -1.0951530959195406, 1.0],
            );
            let near_edge = model.plane(100.0, 100.0);
            let opencv = [-13.951377114796239, -8.878149073052152];
            // Out there a tenth of a millionth of a radian is 4e-6 on the plane.
            assert!((near_edge[0] - opencv[0]).abs() < 1e-7, "{near_edge:?}");
            assert!((near_edge[1] - opencv[1]).abs() < 1e-7, "{near_edge:?}");
        }
    }

    #[test]
    fn ray_should_look_past_90_degrees_through_a_fisheye() {
        // An equidistant lens with no distortion: a pixel's distance from the centre, in
        // focal lengths, is its angle from the axis.
        let model = CameraModel::new(&camera(120.0, "equidistant", &[])).expect("model");
        let fx = 640.0 / (2.0 * 60f64.to_radians().tan());
        let angle = 100f64.to_radians();

        let ray = model.ray(320.0 + angle * fx, 240.0);
        close(ray, [angle.sin(), 0.0, angle.cos()]);
        // Past 90° there is no plane ahead, so the pixel keeps its ray.
        close(model.plane(320.0 + angle * fx, 240.0), ray);
        let quarter = 45f64.to_radians();
        close(
            model.ray(320.0, 240.0 - quarter * fx),
            [0.0, -quarter.sin(), quarter.cos()],
        );
    }

    #[test]
    fn place_should_put_a_pixel_along_its_ray_by_default_and_on_the_plane_when_planar() {
        let model = CameraModel::new(&camera(90.0, "", &[])).expect("model");
        let ray = model.ray(0.0, 0.0);

        let round = model.place(0.0, 0.0, &Projection::default());
        let flat = model.place(
            0.0,
            0.0,
            &Projection {
                distance: 2.0,
                planar: 1.0,
            },
        );
        let half = model.place(
            0.0,
            0.0,
            &Projection {
                distance: 1.0,
                planar: 0.5,
            },
        );

        close(round, ray);
        close(flat, [-2.0, -1.5, 2.0]);
        close(
            half,
            [0, 1, 2].map(|i| (ray[i] + [-1.0, -0.75, 1.0][i]) / 2.0),
        );
    }

    #[test]
    fn new_should_refuse_what_foxglove_refuses() {
        let refused = |c: Calibration| CameraModel::new(&c).expect_err("refused").to_string();
        let mut zero = camera(60.0, "", &[]);
        zero.width = 0;
        let mut fisheye = camera(60.0, "fisheye62", &[]);
        fisheye.d = vec![0.1; 6];
        let mut short = camera(60.0, "", &[]);
        short.p.pop();
        let mut flat = camera(60.0, "", &[]);
        flat.p[0] = 0.0;
        let mut binned = camera(60.0, "", &[]);
        binned.binning = [2, 2];

        assert!(refused(zero).contains("0×480"));
        assert!(refused(fisheye).contains("\"fisheye62\""));
        assert!(refused(short).contains("`P` holds 11 numbers, not 12"));
        assert!(refused(flat).contains("focal length is zero"));
        assert!(refused(binned).contains("binning"));
    }

    #[test]
    fn new_should_take_an_empty_k_as_the_identity_as_foxglove_does() {
        let mut c = camera(60.0, "", &[]);
        c.k.clear();
        let model = CameraModel::new(&c).expect("model");

        close(model.plane(2.0, 3.0), [2.0, 3.0, 1.0]);
    }

    #[test]
    fn frustum_should_run_from_the_camera_to_each_corner_and_round_the_far_edge() {
        let c = camera(90.0, "", &[]);
        let model = CameraModel::new(&c).expect("model");
        let projection = Projection {
            distance: 2.0,
            planar: 1.0,
        };

        let group = frustum(&c, &model, &projection, 0.01, Rgba([124, 107, 255, 255]));

        assert_eq!(group.frame_id, "camera");
        assert!(group.frame_locked);
        let lines = &group.lines[0];
        assert_eq!(lines.kind, LineKind::List);
        assert_eq!(lines.width, 0.01);
        assert_eq!(
            lines.colours,
            VertexColours::One(Rgba([124, 107, 255, 255]))
        );
        // Four lines from the camera, then four edges of ten segments.
        assert_eq!(lines.positions.len(), (8 + 4 * 20) * 3);
        let vertex = |i: usize| &lines.positions[i * 3..i * 3 + 3];
        assert_eq!(vertex(0), [0.0, 0.0, 0.0]);
        assert_eq!(vertex(1), [-2.0, -1.5, 2.0]);
        assert_eq!(vertex(3), [2.0, -1.5, 2.0]);
        assert_eq!(vertex(5), [2.0, 1.5, 2.0]);
        assert_eq!(vertex(7), [-2.0, 1.5, 2.0]);
        // The top edge's first step, a tenth of the way across.
        assert_eq!(vertex(8), [-2.0, -1.5, 2.0]);
        assert_eq!(vertex(9), [-1.6, -1.5, 2.0]);
    }

    #[test]
    fn picture_should_stretch_the_pixels_over_a_mesh_of_its_cells() {
        let c = camera(90.0, "", &[]);
        let model = CameraModel::new(&c).expect("model");
        let projection = Projection {
            distance: 1.0,
            planar: 1.0,
        };
        let pixels = vec![9u8; 4 * 3 * 4];

        let group = picture(
            &c,
            &model,
            &projection,
            (4, 3, pixels.clone()),
            Rgba([255, 255, 255, 255]),
            Time { sec: 5, nsec: 6 },
        );

        assert_eq!(group.stamp, Time { sec: 5, nsec: 6 });
        let p = &group.pictures[0];
        assert_eq!((p.width, p.height), (4, 3));
        assert_eq!((p.columns, p.rows), (PICTURE_CELLS, PICTURE_CELLS));
        assert_eq!(p.pixels, pixels);
        let side = PICTURE_CELLS as usize + 1;
        assert_eq!(p.positions.len(), side * side * 3);
        let vertex = |i: usize, j: usize| &p.positions[(j * side + i) * 3..(j * side + i) * 3 + 3];
        assert_eq!(vertex(0, 0), [-1.0, -0.75, 1.0]);
        assert_eq!(vertex(side - 1, 0), [1.0, -0.75, 1.0]);
        assert_eq!(vertex(0, side - 1), [-1.0, 0.75, 1.0]);
        assert_eq!(vertex(side - 1, side - 1), [1.0, 0.75, 1.0]);
    }

    fn message(fields: Vec<(&str, Value)>) -> Value {
        Value::Message(fields.into_iter().map(|(k, v)| (Arc::from(k), v)).collect())
    }

    fn numbers(values: &[f64]) -> Value {
        Value::Array(values.iter().map(|v| Value::Float(*v)).collect())
    }

    #[test]
    fn from_message_should_read_ros2_lower_case_matrices_and_its_header() {
        let header = message(vec![
            (
                "stamp",
                message(vec![("sec", Value::Int(3)), ("nsec", Value::UInt(0))]),
            ),
            ("frame_id", Value::String("cam".into())),
        ]);
        let info = message(vec![
            ("header", header),
            ("height", Value::UInt(480)),
            ("width", Value::UInt(640)),
            ("distortion_model", Value::String("plumb_bob".into())),
            ("d", numbers(&[0.1, 0.2])),
            ("k", numbers(&[1.0; 9])),
            ("r", numbers(&[2.0; 9])),
            ("p", numbers(&[3.0; 12])),
            ("binning_x", Value::UInt(0)),
            ("binning_y", Value::UInt(0)),
            (
                "roi",
                message(vec![
                    ("x_offset", Value::UInt(4)),
                    ("y_offset", Value::UInt(0)),
                ]),
            ),
        ]);

        let c = Calibration::from_message(&info).expect("read");

        assert_eq!(c.frame_id, "cam");
        assert_eq!(c.stamp.sec, 3);
        assert_eq!((c.width, c.height), (640, 480));
        assert_eq!(c.d, [0.1, 0.2]);
        assert_eq!(c.k, [1.0; 9]);
        assert_eq!(c.r, [2.0; 9]);
        assert_eq!(c.p, [3.0; 12]);
        assert_eq!(c.roi_offset, [4, 0]);
    }

    #[test]
    fn from_message_should_read_a_foxglove_calibration_by_its_own_names() {
        let info = message(vec![
            (
                "timestamp",
                message(vec![("sec", Value::UInt(7)), ("nsec", Value::UInt(8))]),
            ),
            ("frame_id", Value::String("cam".into())),
            ("width", Value::UInt(4)),
            ("height", Value::UInt(2)),
            ("distortion_model", Value::String(String::new())),
            ("D", numbers(&[])),
            ("K", numbers(&[1.0; 9])),
            ("R", numbers(&[1.0; 9])),
            ("P", numbers(&[1.0; 12])),
        ]);

        let c = Calibration::from_message(&info).expect("read");

        assert_eq!(c.frame_id, "cam");
        assert_eq!(c.stamp, Time { sec: 7, nsec: 8 });
        assert_eq!((c.width, c.height), (4, 2));
        assert_eq!(c.p, [1.0; 12]);
        assert!(CameraModel::new(&c).is_ok());
    }
}
