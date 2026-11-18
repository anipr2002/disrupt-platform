//! Point clouds: kept by time, and thinned to what a view can show.
//!
//! A cloud is not a time series. It is one moment's set of points in space, often a
//! million of them, so the rule the rest of the engine keeps (at most one pair of
//! numbers per pixel column) becomes: **a view gets at most as many points as it asks
//! for, and asks for no more than it has pixels.** [`Cloud::thin`] answers that.
//!
//! # Thinning
//!
//! The cloud's bounding cube is divided into a grid of voxels, and one point is kept
//! from each voxel that holds any: a real point, with its own colour, never an
//! average. The grid is the finest that leaves no more voxels holding points than the
//! budget allows. Each step finer halves the voxels along one axis, so at most doubles
//! their number, which means a thinned cloud always uses more than half its budget.
//! Unlike keeping every n-th point, a voxel keeps the thinned cloud even in space: a
//! surface close to the camera, where points are dense, does not crowd out one far
//! away. A cloud the budget holds whole is given whole.
//!
//! Points are put in Z order (a Morton code over the bounding cube, 16 bits an axis)
//! once, when the cloud is made, so that every thinning after is one pass over them:
//! the points of a voxel are next to each other in that order, and the one kept is
//! the middle one.
//!
//! # Keeping
//!
//! [`Clouds`] holds the clouds of a machine's cameras by time, oldest first, within a
//! set amount of memory, so a paused view can show what a camera saw a few seconds
//! ago. What is kept is thinned to [`KEPT_POINTS`], at most one every
//! [`KEEP_EVERY_NS`] a camera ([`Clouds::due`]), because a camera can give a cloud of
//! 15 MB thirty times a second.

use std::collections::VecDeque;
use std::sync::Arc;

/// The most points one view is given. No panel has more pixels than this on any
/// screen the app runs on, and a million points draw in a few milliseconds.
pub const MOST_POINTS: usize = 1_000_000;

/// The most points a cloud is kept with, for looking back and in recordings.
pub const KEPT_POINTS: usize = 50_000;

/// The least time between two clouds kept of one camera.
pub const KEEP_EVERY_NS: i64 = 500_000_000;

/// How much memory the clouds kept may take: about forty seconds of a camera, kept
/// twice a second at [`KEPT_POINTS`].
pub const CLOUD_MEMORY: usize = 64 * 1024 * 1024;

/// Points in space, with a colour each when the cloud has colours.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Points {
    /// Where each point is: x, y and z, in metres.
    pub positions: Vec<[f32; 3]>,
    /// Each point's red, green and blue, in the same order, or `None` for a cloud with
    /// no colour.
    pub colours: Option<Vec<[u8; 3]>>,
}

/// Why a cloud could not be made.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CloudError {
    /// The colours do not pair up with the points.
    #[error("{points} points but {colours} colours")]
    ColoursMismatch {
        /// How many points were given.
        points: usize,
        /// How many colours were given.
        colours: usize,
    },
}

/// A cloud, ready to be thinned.
#[derive(Debug, Clone, PartialEq)]
pub struct Cloud {
    points: Points,
    codes: Vec<u64>,
    side_m: f32,
    voxels: [usize; PREFIXES],
}

/// A cloud thinned for one view.
#[derive(Debug, Clone, PartialEq)]
pub struct Thinned {
    /// The points kept.
    pub points: Points,
    /// The edge of the voxels each kept point stands for, in metres; the longest edge
    /// where they are not cubes. Zero when no point was left out.
    pub voxel_m: f32,
    /// How many points the cloud had.
    pub of: usize,
}

/// Bits of a Morton code: 16 for each axis.
const CODE_BITS: u32 = 3 * CELL_BITS;
/// Lengths a code's prefix can have, from no bits to all of them.
const PREFIXES: usize = CODE_BITS as usize + 1;

impl Cloud {
    /// Makes a cloud of `points`, leaving out any that is not a finite position.
    ///
    /// # Errors
    ///
    /// [`CloudError::ColoursMismatch`] when there are colours, but not one per point.
    pub fn new(points: Points) -> Result<Self, CloudError> {
        let Points { positions, colours } = points;
        if let Some(colours) = &colours
            && colours.len() != positions.len()
        {
            return Err(CloudError::ColoursMismatch {
                points: positions.len(),
                colours: colours.len(),
            });
        }
        let finite: Vec<usize> = (0..positions.len())
            .filter(|&i| positions[i].iter().all(|v| v.is_finite()))
            .collect();
        let mut low = [f32::INFINITY; 3];
        let mut high = [f32::NEG_INFINITY; 3];
        for &i in &finite {
            for axis in 0..3 {
                low[axis] = low[axis].min(positions[i][axis]);
                high[axis] = high[axis].max(positions[i][axis]);
            }
        }
        let side = (0..3)
            .map(|axis| f64::from(high[axis]) - f64::from(low[axis]))
            .fold(0.0, f64::max);
        let scale = if side > 0.0 {
            f64::from(MOST_CELL) / side
        } else {
            0.0
        };

        let order: Vec<(u64, usize)> = finite
            .iter()
            .map(|&i| (morton(positions[i], low, scale), i))
            .collect();
        // By code, then by the order given, so the same points always thin the same way.
        let order = sort_by_code(order);

        let codes: Vec<u64> = order.iter().map(|&(code, _)| code).collect();
        let points = Points {
            positions: order.iter().map(|&(_, i)| positions[i]).collect(),
            colours: colours.map(|colours| order.iter().map(|&(_, i)| colours[i]).collect()),
        };
        // How many voxels hold points with each length of prefix: one more for each
        // pair of neighbours in Z order that a prefix that long tells apart.
        let mut voxels = [0; PREFIXES];
        if !codes.is_empty() {
            let mut first_apart = [0usize; PREFIXES];
            for pair in codes.windows(2) {
                let apart = pair[0] ^ pair[1];
                if apart != 0 {
                    // Codes use the low CODE_BITS bits; the leading zeros above are not theirs.
                    first_apart[(apart.leading_zeros() - (64 - CODE_BITS)) as usize] += 1;
                }
            }
            let mut count = 1;
            for prefix in 0..PREFIXES {
                voxels[prefix] = count;
                count += first_apart[prefix];
            }
        }
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a span of f32 positions fits an f32"
        )]
        let side_m = side as f32;
        Ok(Self {
            points,
            codes,
            side_m,
            voxels,
        })
    }

    /// How many points the cloud has.
    pub fn len(&self) -> usize {
        self.codes.len()
    }

    /// Whether the cloud has no points.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Its points, in Z order rather than the order they were given in.
    pub fn points(&self) -> &Points {
        &self.points
    }

    /// Roughly how much memory the cloud takes, in bytes.
    pub fn bytes(&self) -> usize {
        let colour = if self.points.colours.is_some() { 3 } else { 0 };
        std::mem::size_of::<Self>() + self.len() * (12 + 8 + colour)
    }

    /// At most `budget` of its points, spread evenly in space, as the module explains.
    pub fn thin(&self, budget: usize) -> Thinned {
        let of = self.len();
        if budget >= of {
            return Thinned {
                points: self.points.clone(),
                voxel_m: 0.0,
                of,
            };
        }
        // The longest prefix, so the finest grid, that the budget holds. Counts only grow
        // as the prefix does.
        let Some(prefix) = (0..PREFIXES).rev().find(|&p| self.voxels[p] <= budget) else {
            return Thinned {
                points: Points {
                    positions: Vec::new(),
                    colours: self.points.colours.as_ref().map(|_| Vec::new()),
                },
                voxel_m: 0.0,
                of,
            };
        };
        let shift = CODE_BITS - prefix as u32;
        let mut kept = Vec::with_capacity(self.voxels[prefix]);
        let mut start = 0;
        while start < of {
            let voxel = self.codes[start] >> shift;
            let mut end = start + 1;
            while end < of && self.codes[end] >> shift == voxel {
                end += 1;
            }
            kept.push(start + (end - start) / 2);
            start = end;
        }
        // The axis split least often is z, split once every three bits of prefix.
        let splits = (prefix / 3) as i32;
        let voxel_m = (f64::from(self.side_m) * f64::from(1u32 << CELL_BITS)
            / f64::from(MOST_CELL)
            / f64::from(2.0f32).powi(splits)) as f32;
        Thinned {
            points: Points {
                positions: kept.iter().map(|&i| self.points.positions[i]).collect(),
                colours: self
                    .points
                    .colours
                    .as_ref()
                    .map(|colours| kept.iter().map(|&i| colours[i]).collect()),
            },
            voxel_m,
            of,
        }
    }
}

/// Bits of each axis in a Morton code: a cell of 0.15 mm in a cloud 10 m across.
const CELL_BITS: u32 = 16;
/// The largest cell number along an axis.
const MOST_CELL: u32 = (1 << CELL_BITS) - 1;

/// The Morton code of `position` in the cube whose lowest corner is `low`, with
/// `scale` cells a metre: x, y and z's bits interleaved, x's highest first.
fn morton(position: [f32; 3], low: [f32; 3], scale: f64) -> u64 {
    let cell = |axis: usize| {
        let at = (f64::from(position[axis]) - f64::from(low[axis])) * scale;
        // Inside 0 to MOST_CELL by construction; clamped against rounding.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to the cell range first"
        )]
        let cell = at.round().clamp(0.0, f64::from(MOST_CELL)) as u64;
        spread(cell)
    };
    cell(0) << 2 | cell(1) << 1 | cell(2)
}

/// `order` sorted by code, ties left in the order they were in: a radix sort, sixteen
/// bits a pass, skipping any pass in which every code has the same digit.
fn sort_by_code(order: Vec<(u64, usize)>) -> Vec<(u64, usize)> {
    const DIGIT: u32 = 16;
    const BUCKETS: usize = 1 << DIGIT;
    const PASSES: usize = CODE_BITS.div_ceil(DIGIT) as usize;
    let digit = |code: u64, pass: usize| ((code >> (pass as u32 * DIGIT)) as usize) & (BUCKETS - 1);
    // Every pass's counts in one read of the codes.
    let mut counts = vec![0usize; BUCKETS * PASSES];
    for &(code, _) in &order {
        for pass in 0..PASSES {
            counts[pass * BUCKETS + digit(code, pass)] += 1;
        }
    }
    let mut from = order;
    let mut to = vec![(0, 0); from.len()];
    for pass in 0..PASSES {
        let counts = &mut counts[pass * BUCKETS..(pass + 1) * BUCKETS];
        if counts.contains(&from.len()) {
            continue;
        }
        let mut start = 0;
        for count in counts.iter_mut() {
            let here = *count;
            *count = start;
            start += here;
        }
        for &item in &from {
            let d = digit(item.0, pass);
            to[counts[d]] = item;
            counts[d] += 1;
        }
        std::mem::swap(&mut from, &mut to);
    }
    from
}

/// The low 16 bits of `v`, each moved to every third bit.
fn spread(v: u64) -> u64 {
    let mut x = v & u64::from(MOST_CELL);
    x = (x | x << 32) & 0x001f_0000_0000_ffff;
    x = (x | x << 16) & 0x001f_0000_ff00_00ff;
    x = (x | x << 8) & 0x100f_00f0_0f00_f00f;
    x = (x | x << 4) & 0x10c3_0c30_c30c_30c3;
    x = (x | x << 2) & 0x1249_2492_4924_9249;
    x
}

/// One cloud kept.
#[derive(Debug)]
struct Kept {
    t_ns: i64,
    camera: String,
    cloud: Arc<Cloud>,
}

/// The clouds a machine's cameras took, by time, within a set amount of memory.
#[derive(Debug)]
pub struct Clouds {
    limit: usize,
    bytes: usize,
    kept: VecDeque<Kept>,
}

impl Default for Clouds {
    fn default() -> Self {
        Self::with_limit(CLOUD_MEMORY)
    }
}

impl Clouds {
    /// Keeps at most `limit` bytes of clouds.
    pub fn with_limit(limit: usize) -> Self {
        Self {
            limit,
            bytes: 0,
            kept: VecDeque::new(),
        }
    }

    /// Whether a cloud `camera` took at `t_ns` should be kept: none of its clouds is
    /// kept from less than [`KEEP_EVERY_NS`] before then.
    pub fn due(&self, camera: &str, t_ns: i64) -> bool {
        self.kept
            .iter()
            .rev()
            .find(|k| k.camera == camera)
            .is_none_or(|newest| t_ns - newest.t_ns >= KEEP_EVERY_NS)
    }

    /// Keeps `cloud`, taken by `camera` at `t_ns`, and lets the oldest go until they
    /// fit. A cloud larger than the whole limit is not kept.
    pub fn add(&mut self, camera: &str, t_ns: i64, cloud: Arc<Cloud>) {
        let bytes = cloud.bytes();
        if bytes > self.limit {
            return;
        }
        while self.bytes + bytes > self.limit {
            let Some(oldest) = self.kept.pop_front() else {
                break;
            };
            self.bytes -= oldest.cloud.bytes();
        }
        // Answers to requests made at once may arrive out of order; kept in time order.
        let at = self
            .kept
            .iter()
            .rposition(|k| k.t_ns <= t_ns)
            .map_or(0, |i| i + 1);
        self.kept.insert(
            at,
            Kept {
                t_ns,
                camera: camera.to_owned(),
                cloud,
            },
        );
        self.bytes += bytes;
    }

    /// The newest cloud `camera` took at or before `at_ns`, and when it took it.
    pub fn at(&self, camera: &str, at_ns: i64) -> Option<(i64, Arc<Cloud>)> {
        self.kept
            .iter()
            .rev()
            .find(|k| k.camera == camera && k.t_ns <= at_ns)
            .map(|k| (k.t_ns, Arc::clone(&k.cloud)))
    }

    /// How much memory the clouds kept take, in bytes.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Forgets every cloud, as a new machine is connected to.
    pub fn clear(&mut self) {
        self.kept.clear();
        self.bytes = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cloud of `positions`, coloured by the order they were given in.
    fn cloud(positions: &[[f32; 3]]) -> Cloud {
        let colours = (0..positions.len())
            .map(|i| [(i % 256) as u8, (i / 256 % 256) as u8, 7])
            .collect();
        Cloud::new(Points {
            positions: positions.to_vec(),
            colours: Some(colours),
        })
        .expect("one colour per point")
    }

    /// Points spread through a cube one metre a side, the same every run.
    fn scattered(count: usize) -> Vec<[f32; 3]> {
        let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 40) as f32 / (1u64 << 24) as f32
        };
        (0..count).map(|_| [next(), next(), next()]).collect()
    }

    /// A grid of `n` × `n` × `n` points, `step` metres apart.
    fn grid(n: usize, step: f32) -> Vec<[f32; 3]> {
        let mut points = Vec::new();
        for x in 0..n {
            for y in 0..n {
                for z in 0..n {
                    points.push([x as f32 * step, y as f32 * step, z as f32 * step]);
                }
            }
        }
        points
    }

    fn sorted(mut positions: Vec<[f32; 3]>) -> Vec<[f32; 3]> {
        positions.sort_by(|a, b| a.partial_cmp(b).expect("finite"));
        positions
    }

    #[test]
    fn new_should_leave_out_points_that_are_not_finite() {
        let made = cloud(&[
            [0.0, 0.0, 0.0],
            [f32::NAN, 1.0, 1.0],
            [1.0, f32::INFINITY, 1.0],
        ]);

        assert_eq!(made.points().positions, vec![[0.0, 0.0, 0.0]]);
    }

    #[test]
    fn new_should_keep_each_points_colour_with_it() {
        let made = cloud(&[[f32::NAN, 0.0, 0.0], [1.0, 1.0, 1.0], [0.0, 0.0, 0.0]]);

        let pairs: Vec<_> = made
            .points()
            .positions
            .iter()
            .zip(made.points().colours.as_ref().expect("coloured"))
            .map(|(p, c)| (*p, *c))
            .collect();

        assert_eq!(
            sorted_pairs(pairs),
            vec![([0.0, 0.0, 0.0], [2, 0, 7]), ([1.0, 1.0, 1.0], [1, 0, 7])]
        );
    }

    fn sorted_pairs(mut pairs: Vec<([f32; 3], [u8; 3])>) -> Vec<([f32; 3], [u8; 3])> {
        pairs.sort_by(|a, b| a.0.partial_cmp(&b.0).expect("finite"));
        pairs
    }

    #[test]
    fn new_should_refuse_colours_that_do_not_pair_with_the_points() {
        let made = Cloud::new(Points {
            positions: vec![[0.0; 3]; 3],
            colours: Some(vec![[0; 3]; 2]),
        });

        assert_eq!(
            made,
            Err(CloudError::ColoursMismatch {
                points: 3,
                colours: 2
            })
        );
    }

    #[test]
    fn thin_should_give_the_whole_cloud_when_the_budget_holds_it() {
        let positions = scattered(1_000);
        let made = cloud(&positions);

        let thinned = made.thin(1_000);

        assert_eq!(
            (
                sorted(thinned.points.positions),
                thinned.voxel_m,
                thinned.of
            ),
            (sorted(positions), 0.0, 1_000)
        );
    }

    #[test]
    fn thin_should_give_no_more_points_than_the_budget() {
        let made = cloud(&scattered(10_000));

        let sizes: Vec<usize> = [1, 10, 100, 1_000, 9_999]
            .into_iter()
            .map(|budget| made.thin(budget).points.positions.len())
            .collect();

        assert!(
            sizes
                .iter()
                .zip([1, 10, 100, 1_000, 9_999])
                .all(|(s, b)| *s <= b),
            "{sizes:?}"
        );
    }

    #[test]
    fn thin_should_use_more_than_half_the_budget() {
        let made = cloud(&scattered(10_000));

        let sizes: Vec<usize> = [10, 100, 1_000, 9_999]
            .into_iter()
            .map(|budget| made.thin(budget).points.positions.len())
            .collect();

        assert!(
            sizes
                .iter()
                .zip([10, 100, 1_000, 9_999])
                .all(|(s, b)| *s * 2 > b),
            "{sizes:?}"
        );
    }

    #[test]
    fn thin_should_give_nothing_for_a_budget_of_none() {
        let made = cloud(&scattered(100));

        assert_eq!(made.thin(0).points.positions.len(), 0);
    }

    #[test]
    fn thin_should_give_nothing_from_an_empty_cloud() {
        let made = cloud(&[]);

        assert_eq!(
            (made.thin(10).points.positions.len(), made.thin(10).of),
            (0, 0)
        );
    }

    #[test]
    fn thin_should_keep_one_point_from_each_voxel() {
        // Two clumps a metre apart: a budget of two keeps one point of each.
        let mut positions: Vec<[f32; 3]> = scattered(50)
            .into_iter()
            .map(|[x, y, z]| [x * 0.01, y * 0.01, z * 0.01])
            .collect();
        positions.extend(
            scattered(50)
                .into_iter()
                .map(|[x, y, z]| [1.0 + x * 0.01, 1.0 + y * 0.01, 1.0 + z * 0.01]),
        );
        let made = cloud(&positions);

        let kept = made.thin(2).points.positions;

        assert_eq!(kept.len(), 2);
        assert!(kept[0][0] < 0.5 && kept[1][0] > 0.5, "{kept:?}");
    }

    #[test]
    fn thin_should_keep_real_points_with_their_own_colours() {
        let positions = scattered(5_000);
        let made = cloud(&positions);

        let thinned = made.thin(300);

        let colours = thinned.points.colours.expect("coloured");
        for (position, colour) in thinned.points.positions.iter().zip(&colours) {
            let given = positions
                .iter()
                .position(|p| p == position)
                .expect("a point that was given");
            assert_eq!(
                *colour,
                [(given % 256) as u8, (given / 256 % 256) as u8, 7],
                "{position:?}"
            );
        }
    }

    #[test]
    fn thin_should_keep_a_cloud_with_no_colours_without_them() {
        let made = Cloud::new(Points {
            positions: scattered(100),
            colours: None,
        })
        .expect("no colours to pair");

        assert_eq!(made.thin(10).points.colours, None);
    }

    #[test]
    fn thin_should_not_let_a_dense_clump_crowd_out_the_rest() {
        // Nine thousand points in a corner a centimetre across, a thousand through the
        // rest of the metre cube. Every hundredth point would give the clump nine in
        // ten of the points kept; a voxel gives it the few voxels it fills.
        let mut positions: Vec<[f32; 3]> = scattered(9_000)
            .into_iter()
            .map(|[x, y, z]| [x * 0.01, y * 0.01, z * 0.01])
            .collect();
        positions.extend(scattered(1_000));
        let made = cloud(&positions);

        let kept = made.thin(100).points.positions;
        let in_clump = kept.iter().filter(|p| p.iter().all(|&v| v <= 0.01)).count();

        assert!(in_clump <= 10, "{in_clump} of {} in the clump", kept.len());
    }

    #[test]
    fn thin_should_say_how_large_its_voxels_were() {
        // A 4 × 4 × 4 grid over a cube 0.3 m a side; eight voxels of 0.15 m hold it.
        let made = cloud(&grid(4, 0.1));

        let thinned = made.thin(8);

        assert_eq!(thinned.points.positions.len(), 8);
        assert!((thinned.voxel_m - 0.15).abs() < 1e-4, "{}", thinned.voxel_m);
    }

    #[test]
    fn thin_should_say_how_many_points_the_cloud_had() {
        let made = cloud(&scattered(1_234));

        assert_eq!(made.thin(10).of, 1_234);
    }

    #[test]
    fn thin_should_count_points_in_one_place_as_one() {
        let made = cloud(&[[0.5, 0.5, 0.5]; 100]);

        assert_eq!(made.thin(10).points.positions, vec![[0.5, 0.5, 0.5]]);
    }

    #[test]
    fn bytes_should_count_at_least_each_points_position_and_colour() {
        let small = cloud(&scattered(10));
        let large = cloud(&scattered(1_000));

        assert!(large.bytes() - small.bytes() >= 990 * (12 + 3));
    }

    #[test]
    fn sort_by_code_should_order_by_code_and_leave_ties_in_order() {
        // Codes that differ in every digit, with each code given three times.
        let mut state: u64 = 0x1234_5678_9abc_def1;
        let codes: Vec<u64> = (0..3_000)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state >> (64 - CODE_BITS)
            })
            .collect();
        let order: Vec<(u64, usize)> = (0..9_000).map(|i| (codes[i % 3_000], i)).collect();
        let mut expected = order.clone();
        expected.sort_unstable();

        assert_eq!(sort_by_code(order), expected);
    }

    fn kept(clouds: &Clouds, camera: &str, at_ns: i64) -> Option<i64> {
        clouds.at(camera, at_ns).map(|(t_ns, _)| t_ns)
    }

    fn sized(points: usize) -> Arc<Cloud> {
        Arc::new(cloud(&scattered(points)))
    }

    #[test]
    fn at_should_give_the_newest_cloud_taken_by_then() {
        let mut clouds = Clouds::default();
        clouds.add("cam1", 100, sized(10));
        clouds.add("cam1", 200, sized(10));

        assert_eq!(
            (
                kept(&clouds, "cam1", 99),
                kept(&clouds, "cam1", 150),
                kept(&clouds, "cam1", 900)
            ),
            (None, Some(100), Some(200))
        );
    }

    #[test]
    fn at_should_keep_each_cameras_clouds_apart() {
        let mut clouds = Clouds::default();
        clouds.add("cam1", 100, sized(10));
        clouds.add("cam2", 200, sized(10));

        assert_eq!(
            (kept(&clouds, "cam1", 900), kept(&clouds, "cam3", 900)),
            (Some(100), None)
        );
    }

    #[test]
    fn a_cloud_that_arrives_late_should_be_kept_in_time_order() {
        let mut clouds = Clouds::default();
        clouds.add("cam1", 200, sized(10));
        clouds.add("cam1", 100, sized(10));

        assert_eq!(
            (kept(&clouds, "cam1", 150), kept(&clouds, "cam1", 250)),
            (Some(100), Some(200))
        );
    }

    #[test]
    fn the_oldest_should_go_once_the_clouds_take_more_than_the_limit() {
        let one = sized(10).bytes();
        let mut clouds = Clouds::with_limit(one * 2 + one / 2);
        clouds.add("cam1", 100, sized(10));
        clouds.add("cam1", 200, sized(10));

        clouds.add("cam1", 300, sized(10));

        assert_eq!(
            (
                kept(&clouds, "cam1", 150),
                kept(&clouds, "cam1", 250),
                clouds.bytes()
            ),
            (None, Some(200), one * 2)
        );
    }

    #[test]
    fn a_cloud_larger_than_the_limit_should_not_be_kept_nor_push_out_the_rest() {
        let mut clouds = Clouds::with_limit(sized(10).bytes() * 2);
        clouds.add("cam1", 100, sized(10));

        clouds.add("cam1", 200, sized(1_000));

        assert_eq!(kept(&clouds, "cam1", 900), Some(100));
    }

    #[test]
    fn clear_should_forget_every_cloud() {
        let mut clouds = Clouds::default();
        clouds.add("cam1", 100, sized(10));

        clouds.clear();

        assert_eq!((kept(&clouds, "cam1", 900), clouds.bytes()), (None, 0));
    }

    #[test]
    fn due_should_wait_a_while_after_the_last_cloud_kept() {
        let mut clouds = Clouds::default();
        clouds.add("cam1", 1_000, sized(10));

        assert_eq!(
            (
                clouds.due("cam1", 1_000 + KEEP_EVERY_NS - 1),
                clouds.due("cam1", 1_000 + KEEP_EVERY_NS)
            ),
            (false, true)
        );
    }

    #[test]
    fn due_should_not_wait_on_another_cameras_clouds() {
        let mut clouds = Clouds::default();
        clouds.add("cam1", 1_000, sized(10));

        assert!(clouds.due("cam2", 1_001));
    }
}
