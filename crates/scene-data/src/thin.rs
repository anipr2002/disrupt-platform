//! Thinning points to a budget, evenly in space: the engine's way (`disrupt_engine::cloud`),
//! for one cloud at a time.
//!
//! The cloud's bounding cube is divided into a grid of voxels, and from each voxel that
//! holds points one real point is kept, the middle one in Z order: never an average, so
//! every value drawn was measured. The grid is the finest that leaves no more voxels
//! holding points than the budget allows; each step finer at most doubles their number,
//! so a thinned cloud uses more than half its budget whenever the finest grid has that
//! many voxels. A dense surface near the sensor cannot crowd out one far away, as
//! keeping every n-th point would let it.
//!
//! The engine sorts a cloud into Z order once and thins it for many views; a live cloud
//! here is new with every message and thinned once, so the sort is the whole cost. Each
//! point's Morton code and its index share one `u64` (the index in the low bits), so the
//! radix sort moves 8 bytes a point rather than the engine's 16, and the bits an axis
//! are what the index leaves: 14 for up to 4,194,304 points (a cell of 0.6 mm in a cloud
//! 10 m across), 13 beyond. Nothing here depends on the engine's code: its `Cloud` keeps
//! only red, green and blue for each point, where a cloud here carries any of its fields.

/// Which points were kept.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Thinned {
    /// The indices of the points kept, in Z order; `None` when every point was.
    pub kept: Option<Vec<u32>>,
    /// The edge of the voxels each kept point stands for, in metres; the longest edge
    /// where they are not cubes. 0 when every point was kept.
    pub voxel_m: f32,
}

/// At most `budget` of the points whose x, y and z follow one another in `positions`,
/// spread evenly in space. Every position must be finite, and there may be no more than
/// `u32::MAX` points.
pub(crate) fn thin(positions: &[f32], budget: usize) -> Thinned {
    let n = positions.len() / 3;
    if budget >= n {
        return Thinned {
            kept: None,
            voxel_m: 0.0,
        };
    }
    if budget == 0 {
        return Thinned {
            kept: Some(Vec::new()),
            voxel_m: 0.0,
        };
    }
    let index_bits = u64::BITS - (n as u64).leading_zeros();
    let axis_bits = ((u64::BITS - index_bits) / 3).min(16);
    let code_bits = 3 * axis_bits;
    let most_cell = (1u64 << axis_bits) - 1;

    let mut low = [f32::INFINITY; 3];
    let mut high = [f32::NEG_INFINITY; 3];
    for point in positions.as_chunks::<3>().0 {
        for axis in 0..3 {
            low[axis] = low[axis].min(point[axis]);
            high[axis] = high[axis].max(point[axis]);
        }
    }
    let side = (0..3)
        .map(|axis| f64::from(high[axis]) - f64::from(low[axis]))
        .fold(0.0, f64::max);
    let scale = if side > 0.0 {
        most_cell as f64 / side
    } else {
        0.0
    };

    let mut keys: Vec<u64> = positions
        .as_chunks::<3>()
        .0
        .iter()
        .enumerate()
        .map(|(i, point)| {
            let cell = |axis: usize| {
                let at = (f64::from(point[axis]) - f64::from(low[axis])) * scale;
                // Inside 0 to most_cell by construction; clamped against rounding.
                spread(at.round().clamp(0.0, most_cell as f64) as u64)
            };
            let code = cell(0) << 2 | cell(1) << 1 | cell(2);
            code << index_bits | i as u64
        })
        .collect();
    radix_sort(&mut keys, index_bits, code_bits);

    // How many voxels hold points at each length of code prefix: one more for each pair
    // of neighbours in Z order that a prefix that long tells apart.
    let prefixes = code_bits as usize + 1;
    let mut first_apart = vec![0usize; prefixes];
    for pair in keys.windows(2) {
        let apart = (pair[0] ^ pair[1]) >> index_bits;
        if apart != 0 {
            first_apart[(apart.leading_zeros() - (u64::BITS - code_bits)) as usize] += 1;
        }
    }
    let mut voxels = vec![0usize; prefixes];
    let mut count = 1;
    for prefix in 0..prefixes {
        voxels[prefix] = count;
        count += first_apart[prefix];
    }
    // The longest prefix, so the finest grid, the budget holds; a prefix of no bits is one
    // voxel, which any budget of at least one holds.
    let prefix = (0..prefixes)
        .rev()
        .find(|&p| voxels[p] <= budget)
        .unwrap_or(0);

    let shift = index_bits + code_bits - prefix as u32;
    let index_mask = (1u64 << index_bits) - 1;
    let mut kept = Vec::with_capacity(voxels[prefix]);
    let mut start = 0;
    while start < n {
        let voxel = keys[start] >> shift;
        let mut end = start + 1;
        while end < n && keys[end] >> shift == voxel {
            end += 1;
        }
        // At most u32::MAX points, so the index fits.
        kept.push((keys[start + (end - start) / 2] & index_mask) as u32);
        start = end;
    }
    // The axis split least often is z, split once every three bits of prefix.
    let splits = (prefix / 3) as i32;
    let voxel_m = (side * (1u64 << axis_bits) as f64 / most_cell as f64 / 2f64.powi(splits)) as f32;
    Thinned {
        kept: Some(kept),
        voxel_m,
    }
}

/// Sorts `keys` by their bits from `low` up to `low + bits`, leaving keys that tie in the
/// order they were in: a radix sort of as few passes of at most 14 bits as cover them,
/// skipping any pass in which every key has the same digit.
fn radix_sort(keys: &mut Vec<u64>, low: u32, bits: u32) {
    const MOST_DIGIT: u32 = 14;
    let passes = bits.div_ceil(MOST_DIGIT).max(1);
    let digit_bits = bits.div_ceil(passes);
    let buckets = 1usize << digit_bits;
    let mask = (buckets - 1) as u64;
    let digit = |key: u64, pass: u32| ((key >> (low + pass * digit_bits)) & mask) as usize;
    // Every pass's counts in one read of the keys.
    let mut counts = vec![0usize; buckets * passes as usize];
    for &key in keys.iter() {
        for pass in 0..passes {
            counts[pass as usize * buckets + digit(key, pass)] += 1;
        }
    }
    let mut to = vec![0u64; keys.len()];
    for pass in 0..passes {
        let counts = &mut counts[pass as usize * buckets..(pass as usize + 1) * buckets];
        if counts.contains(&keys.len()) {
            continue;
        }
        let mut start = 0;
        for count in counts.iter_mut() {
            let here = *count;
            *count = start;
            start += here;
        }
        for &key in keys.iter() {
            let d = digit(key, pass);
            to[counts[d]] = key;
            counts[d] += 1;
        }
        std::mem::swap(keys, &mut to);
    }
}

/// The low 16 bits of `v`, each moved to every third bit.
fn spread(v: u64) -> u64 {
    let mut x = v & 0xffff;
    x = (x | x << 32) & 0x001f_0000_0000_ffff;
    x = (x | x << 16) & 0x001f_0000_ff00_00ff;
    x = (x | x << 8) & 0x100f_00f0_0f00_f00f;
    x = (x | x << 4) & 0x10c3_0c30_c30c_30c3;
    x = (x | x << 2) & 0x1249_2492_4924_9249;
    x
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grid of `side`³ points, a metre apart, from the origin.
    fn lattice(side: usize) -> Vec<f32> {
        let mut out = Vec::new();
        for x in 0..side {
            for y in 0..side {
                for z in 0..side {
                    out.extend([x as f32, y as f32, z as f32]);
                }
            }
        }
        out
    }

    fn kept(thinned: &Thinned) -> &[u32] {
        thinned.kept.as_deref().unwrap()
    }

    #[test]
    fn thin_should_keep_every_point_when_the_budget_holds_them() {
        let positions = lattice(3);

        let thinned = thin(&positions, 27);

        assert_eq!(
            thinned,
            Thinned {
                kept: None,
                voxel_m: 0.0
            }
        );
    }

    #[test]
    fn thin_should_keep_nothing_for_a_budget_of_zero() {
        assert_eq!(kept(&thin(&lattice(2), 0)), &[] as &[u32]);
    }

    #[test]
    fn thin_should_keep_no_more_than_the_budget_and_more_than_half_of_it() {
        let positions = lattice(20);

        for budget in [1, 7, 100, 999, 4321, 7999] {
            let n = kept(&thin(&positions, budget)).len();

            assert!(n <= budget, "{n} for {budget}");
            assert!(2 * n > budget, "{n} for {budget}");
        }
    }

    #[test]
    fn thin_should_keep_each_point_at_most_once() {
        let thinned = thin(&lattice(10), 300);
        let mut indices = kept(&thinned).to_vec();
        indices.sort_unstable();
        indices.dedup();

        assert_eq!(indices.len(), kept(&thinned).len());
    }

    // A dense clump beside a sparse cloud: keeping every n-th point would keep almost only
    // the clump.
    #[test]
    fn thin_should_not_let_a_dense_clump_crowd_out_a_sparse_cloud() {
        let mut positions = lattice(10);
        let sparse = positions.len() / 3;
        for i in 0..100_000 {
            let f = i as f32 * 1e-6;
            positions.extend([100.0 + f, 100.0, 100.0]);
        }

        let thinned = thin(&positions, 2_000);

        let from_sparse = kept(&thinned)
            .iter()
            .filter(|&&i| (i as usize) < sparse)
            .count();
        assert!(
            from_sparse > 900,
            "{from_sparse} of the sparse cloud's 1,000"
        );
    }

    #[test]
    fn thin_should_keep_one_point_of_a_cloud_all_in_one_place() {
        let positions = [1.0f32, 2.0, 3.0].repeat(10);

        assert_eq!(kept(&thin(&positions, 5)).len(), 1);
    }

    #[test]
    fn thin_should_give_the_same_points_every_time() {
        let positions = lattice(12);

        assert_eq!(thin(&positions, 500), thin(&positions, 500));
    }

    #[test]
    fn thin_should_say_how_large_its_voxels_are() {
        // 8 points at the corners of a 1 m cube, kept to one: one voxel the size of the cube.
        let positions = lattice(2);

        let thinned = thin(&positions, 1);

        assert!((thinned.voxel_m - 1.0).abs() < 1e-3, "{}", thinned.voxel_m);
    }

    #[test]
    fn radix_sort_should_sort_by_the_bits_given_and_keep_ties_in_order() {
        // Codes in bits 4 and up (3, 1, 3, 0, 1); each key's place in bits 0 to 3.
        let mut keys = vec![0x30, 0x11, 0x32, 0x03, 0x14];

        radix_sort(&mut keys, 4, 30);

        assert_eq!(keys, [0x03, 0x11, 0x14, 0x30, 0x32]);
    }

    #[test]
    fn spread_should_move_each_bit_to_every_third() {
        assert_eq!(spread(0b111), 0b1001001);
    }
}
