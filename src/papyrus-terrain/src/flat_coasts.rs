//! Shape a shallow shelf and gentler beach along the boundary-connected sea.
use crate::ocean::{self, ENCLOSED, LAND, OCEAN};

pub const VERSION: &str = "mapper-flat-coasts-1";
const SEA_LEVEL: i16 = 16383;
const METRES_PER_HEIGHT_UNIT: f32 = 1000.0 / 32766.0;
const SHELF_WIDTH: f32 = 100.0;
const BEACH_WIDTH: f32 = 48.0;

fn smooth_step(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

pub fn apply(
    height: &mut [i16],
    height_resolution: usize,
    surface_resolution: usize,
    size: u32,
    cancelled: impl Fn() -> bool,
) -> Result<bool, String> {
    let Some(mask) =
        ocean::classify_height(height, height_resolution, surface_resolution, &cancelled)?
    else {
        return Ok(false);
    };
    if size == 0 {
        return Err("Flat coasts require a positive world size".into());
    }
    let n = mask.resolution;
    let mut distance = vec![u16::MAX; n * n];
    let mut has_shore = false;
    for (z, row) in distance.chunks_exact_mut(n).enumerate() {
        if cancelled() {
            return Ok(false);
        }
        for (x, cell) in row.iter_mut().enumerate() {
            let i = z * n + x;
            if mask.classification[i] == OCEAN
                && ((x > 0 && mask.classification[i - 1] == LAND)
                    || (x + 1 < n && mask.classification[i + 1] == LAND)
                    || (z > 0 && mask.classification[i - n] == LAND)
                    || (z + 1 < n && mask.classification[i + n] == LAND))
            {
                *cell = 0;
                has_shore = true;
            }
        }
    }
    if !has_shore {
        return Ok(true);
    }

    // Two passes approximate Euclidean distance on the smaller surface grid.
    for reverse in [false, true] {
        for row in 0..n {
            if cancelled() {
                return Ok(false);
            }
            let z = if reverse { n - 1 - row } else { row };
            let vertical = if reverse {
                (z + 1 < n).then_some(z + 1)
            } else {
                z.checked_sub(1)
            };
            for column in 0..n {
                let x = if reverse { n - 1 - column } else { column };
                let i = z * n + x;
                let horizontal = if reverse {
                    (x + 1 < n).then_some(x + 1)
                } else {
                    x.checked_sub(1)
                };
                let mut nearest = distance[i];
                if let Some(other) = horizontal {
                    nearest = nearest.min(distance[z * n + other].saturating_add(3));
                }
                if let Some(other) = vertical {
                    nearest = nearest.min(distance[other * n + x].saturating_add(3));
                    if x > 0 {
                        nearest = nearest.min(distance[other * n + x - 1].saturating_add(4));
                    }
                    if x + 1 < n {
                        nearest = nearest.min(distance[other * n + x + 1].saturating_add(4));
                    }
                }
                distance[i] = nearest;
            }
        }
    }

    let cell_metres = size as f32 / (n - 1) as f32;
    let axis: Vec<_> = (0..height_resolution)
        .map(|i| {
            let grid = i as f32 * (n - 1) as f32 / (height_resolution - 1) as f32;
            let start = grid as usize;
            (
                start,
                (start + 1).min(n - 1),
                grid.fract(),
                grid.round() as usize,
            )
        })
        .collect();
    for (z, row) in height.chunks_exact_mut(height_resolution).enumerate() {
        if cancelled() {
            return Ok(false);
        }
        let (z0, z1, tz, nearest_z) = axis[z];
        for (x, h) in row.iter_mut().enumerate() {
            let (x0, x1, tx, nearest_x) = axis[x];
            let kind = mask.classification[nearest_z * n + nearest_x];
            if kind == ENCLOSED || (*h <= SEA_LEVEL && kind != OCEAN) {
                continue;
            }
            let at = |x, z| f32::from(distance[z * n + x]);
            let top = at(x0, z0) + (at(x1, z0) - at(x0, z0)) * tx;
            let bottom = at(x0, z1) + (at(x1, z1) - at(x0, z1)) * tx;
            let metres = (top + (bottom - top) * tz) * (cell_metres / 3.0);
            let elevation = f32::from(*h - SEA_LEVEL) * METRES_PER_HEIGHT_UNIT;
            let change = if elevation <= 0.0 {
                let shelf = -1.5 - metres * 0.04;
                (shelf - elevation).max(0.0)
                    * (1.0 - smooth_step(metres / SHELF_WIDTH))
                    * (1.0 - smooth_step((-elevation - 12.0) / 33.0))
            } else {
                let beach = 1.25 + metres * 0.09;
                (beach - elevation).min(0.0)
                    * (1.0 - smooth_step(metres / BEACH_WIDTH))
                    * (1.0 - smooth_step((elevation - 12.0) / 12.0))
            };
            *h += (change / METRES_PER_HEIGHT_UNIT).round() as i16;
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(metres: f32) -> i16 {
        SEA_LEVEL + (metres / METRES_PER_HEIGHT_UNIT).round() as i16
    }

    #[test]
    fn flattens_ocean_shores_within_the_coastal_band() {
        let n = 129;
        let mut terrain = vec![encode(10.0); n * n];
        for row in terrain.chunks_exact_mut(n) {
            row[..24].fill(encode(-15.0));
        }
        for z in 52..77 {
            terrain[z * n + 33..z * n + 53].fill(encode(-12.0));
        }
        terrain[24] = encode(35.0);
        let original = terrain.clone();
        assert!(apply(&mut terrain, n, 128, 640, || false).unwrap());
        assert!(terrain[40 * n + 22] > original[40 * n + 22]);
        assert!(terrain[40 * n + 26] < original[40 * n + 26]);
        assert_eq!(terrain[40 * n], original[40 * n]);
        assert_eq!(terrain[64 * n + 37], original[64 * n + 37]);
        assert_eq!(terrain[24], original[24]);
        assert!(
            original
                .iter()
                .zip(&terrain)
                .all(|(before, after)| { (*before <= SEA_LEVEL) == (*after <= SEA_LEVEL) })
        );
    }
}
