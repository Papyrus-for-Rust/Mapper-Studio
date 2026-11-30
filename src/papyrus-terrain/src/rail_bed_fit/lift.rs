//! Late clearance adjustment after terrain and paths have been composed.
use super::{Join, root};
use crate::{
    native_layers::Layers,
    path_geometry::Path,
    path_terrain::{Grid, sample_height},
    rail_bed::FittedTrack,
    rail_grade,
};

const MAX_CONTROLS: usize = 131_072;
const MAX_CORRECTION: f32 = 1.0;
const CLEARANCE_TOLERANCE: f32 = 0.15;

/// Adjust the fitted controls against the final terrain while preserving XZ,
/// authored socket poses, and the existing junction elevations relative to one
/// another. Leave deep crossings and terrain holes to the earlier bed pass.
pub fn adjust(
    tracks: &mut [FittedTrack],
    joins: &[Join],
    layers: &Layers,
    alpha: &[u8],
    excluded_topology: u32,
    terrain_offset: f32,
    maximum_grade: f32,
    cancelled: impl Fn() -> bool,
) -> Result<Option<usize>, String> {
    let n = layers.surface_resolution;
    if n == 0
        || layers.topology.len() != n.saturating_mul(n)
        || alpha.len() != layers.topology.len()
    {
        return Err("Rail clearance layers have different dimensions".into());
    }
    let mut offsets = vec![0];
    for track in tracks.iter() {
        offsets.push(offsets.last().unwrap() + track.path.points().len());
    }
    let count = *offsets.last().unwrap();
    if count > MAX_CONTROLS || joins.len() > 512 {
        return Err("Rail clearance exceeds its control allowance".into());
    }
    let mut parents: Vec<_> = (0..count).collect();
    let mut union = |a, b| {
        let a = root(&mut parents, a);
        let b = root(&mut parents, b);
        parents[a.max(b)] = a.min(b);
    };
    for (i, track) in tracks.iter().enumerate() {
        if track.path.is_circular() {
            union(offsets[i], offsets[i + 1] - 1);
        }
    }
    let neighborhood = |id, control: usize| -> Result<std::ops::RangeInclusive<usize>, String> {
        let i = tracks
            .iter()
            .position(|track| track.id == id)
            .ok_or("Unknown rail clearance junction")?;
        let len = tracks[i].path.points().len();
        if control >= len {
            return Err("Invalid rail clearance junction control".into());
        }
        Ok(offsets[i] + control.saturating_sub(1)..=offsets[i] + (control + 1).min(len - 1))
    };
    for join in joins {
        let a = neighborhood(join.a_track, join.a_control)?;
        let b = neighborhood(join.b_track, join.b_control)?;
        let first = *a.start();
        for index in a.chain(b) {
            union(first, index);
        }
    }
    let groups: Vec<_> = (0..count).map(|i| root(&mut parents, i)).collect();
    let mut fixed = vec![false; count];
    let mut shifts = vec![0.; count];
    let grid = Grid {
        size: layers.size as f32,
        resolution: layers.height_resolution,
        origin_y: -500.,
        vertical_span: 1000.,
        height: &layers.height,
    };
    for (i, track) in tracks.iter().enumerate() {
        for (j, &p) in track.path.points().iter().enumerate() {
            if cancelled() {
                return Ok(None);
            }
            let index = offsets[i] + j;
            let [x, z] = [p[0], p[2]]
                .map(|p| ((p / grid.size + 0.5) * n as f32).clamp(0., (n - 1) as f32) as usize);
            let cell = z * n + x;
            let difference = sample_height(grid, p)? - terrain_offset - p[1];
            if (track.preserve_start && j < 2)
                || alpha[cell] < 128
                || layers.topology[cell] as u32 & excluded_topology != 0
                || difference < -2. * MAX_CORRECTION
            {
                fixed[groups[index]] = true;
            } else if difference.abs() > CLEARANCE_TOLERANCE {
                shifts[index] = difference.clamp(-MAX_CORRECTION, MAX_CORRECTION);
            }
        }
    }
    let mut members = vec![0u32; count];
    let mut totals = vec![0.; count];
    for &group in &groups {
        members[group] += 1;
    }
    let mut synchronize = |shifts: &mut [f32]| {
        totals.fill(0.);
        for (&group, &shift) in groups.iter().zip(shifts.iter()) {
            totals[group] += shift;
        }
        for (i, shift) in shifts.iter_mut().enumerate() {
            let group = groups[i];
            *shift = if fixed[group] {
                0.
            } else {
                totals[group] / members[group] as f32
            };
        }
    };
    synchronize(&mut shifts);
    let mut smoothed = shifts.clone();
    for _ in 0..3 {
        for limits in offsets.windows(2) {
            let (first, last) = (limits[0], limits[1] - 1);
            for i in first + 1..last {
                smoothed[i] = (shifts[i - 1] + 2. * shifts[i] + shifts[i + 1]) * 0.25;
            }
        }
        std::mem::swap(&mut smoothed, &mut shifts);
        smoothed.copy_from_slice(&shifts);
        synchronize(&mut shifts);
    }
    let changed = shifts.iter().filter(|s| s.abs() > 0.001).count();
    if changed == 0 {
        return Ok(Some(0));
    }
    let grade = rail_grade::Settings {
        maximum_work: 1_000_000,
        maximum_depth: 24,
        absolute_tolerance: 0.0001,
    };
    for scale in [1., 0.5, 0.25, 0.125] {
        let mut adjusted: Vec<Path> = Vec::with_capacity(tracks.len());
        for (i, track) in tracks.iter().enumerate() {
            let heights: Vec<_> = track
                .path
                .points()
                .iter()
                .zip(&shifts[offsets[i]..offsets[i + 1]])
                .map(|(p, shift)| p[1] + scale * shift)
                .collect();
            let Some(path) = track
                .path
                .refit_heights(
                    &heights,
                    0,
                    &vec![0.; heights.len()],
                    MAX_CONTROLS,
                    &cancelled,
                )
                .map_err(|error| format!("Rail clearance refit failed: {error:?}"))?
            else {
                return Ok(None);
            };
            let Some(audit) = rail_grade::analyze(&path, grade, &cancelled)
                .map_err(|error| format!("Rail clearance grade check failed: {error:?}"))?
            else {
                return Ok(None);
            };
            if audit
                .maximum_grade_upper_bound
                .is_none_or(|upper| upper > f64::from(maximum_grade))
            {
                break;
            }
            adjusted.push(path);
        }
        if adjusted.len() == tracks.len() {
            for (track, path) in tracks.iter_mut().zip(adjusted) {
                track.maximum_discrete_grade = path
                    .points()
                    .windows(2)
                    .map(|pair| {
                        let [dx, dy, dz] = std::array::from_fn(|i| pair[1][i] - pair[0][i]);
                        dy.abs() / dx.hypot(dz)
                    })
                    .fold(0., f32::max);
                track.path = path;
            }
            return Ok(Some(changed));
        }
    }
    // The earlier bed already passed its connected continuous grade checks.
    Ok(Some(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjusts_joined_track_centers_together_and_pins_authored_socket() {
        let layers = Layers {
            size: 1000,
            terrain_seed: 1,
            biome_seed: 2,
            height_resolution: 33,
            surface_resolution: 32,
            height: vec![crate::erosion::encode(0.5); 33 * 33],
            topology: vec![0; 32 * 32],
            splat: vec![],
            biome: vec![],
            normalized_biome_cells: 0,
            normalized_splat_cells: 0,
        };
        let track = |id, preserve_start, points: &[[f32; 3]]| FittedTrack {
            id,
            preserve_start,
            path: Path::from_controls(points, 256, || false).unwrap().unwrap(),
            maximum_discrete_grade: 0.,
        };
        let mut tracks = [
            track(
                1,
                false,
                &[
                    [-45., 0., 0.],
                    [-30., 0., 0.],
                    [-15., 0., 0.],
                    [0., 0., 0.],
                    [15., 0., 0.],
                    [30., 0., 0.],
                    [45., 0., 0.],
                ],
            ),
            track(
                2,
                true,
                &[[-45., 0., 6.], [-30., 0., 4.], [-15., 0., 1.], [0., 0., 0.]],
            ),
        ];
        let joins = [Join {
            a_track: 1,
            a_control: 3,
            b_track: 2,
            b_control: 3,
        }];
        let alpha = vec![255; 32 * 32];
        assert_eq!(
            adjust(
                &mut tracks,
                &joins,
                &layers,
                &alpha,
                0,
                -0.125,
                0.15,
                || true
            )
            .unwrap(),
            None
        );
        assert!(
            adjust(
                &mut tracks,
                &joins,
                &layers,
                &alpha,
                0,
                -0.125,
                0.15,
                || false
            )
            .unwrap()
            .unwrap()
                > 0
        );
        assert_eq!(tracks[1].path.points()[0], [-45., 0., 6.]);
        assert_eq!(tracks[1].path.points()[1], [-30., 0., 4.]);
        assert_eq!(tracks[0].path.points()[3], tracks[1].path.points()[3]);
        assert!(tracks[0].path.points()[3][1] > 0.);
    }
}
