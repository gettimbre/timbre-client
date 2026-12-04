//! Pure 7x7 3D spherical lattice projector for all 12 Timbre Pulse sphere modes.

use std::f32::consts::PI;
use timbre_client_kernel::SphereMode;

const LAT_STEPS: u8 = 7;
const LON_STEPS: u8 = 14;
const RADIUS_NORM: f32 = 0.43;

/// One foreshortened monochrome lattice tile in normalized `0.0..=1.0` bounds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SphereQuad {
    /// Horizontal center in `0.0..=1.0`.
    pub x_norm: f32,
    /// Vertical center in `0.0..=1.0`.
    pub y_norm: f32,
    /// Foreshortened width in normalized viewport units.
    pub width_norm: f32,
    /// Foreshortened height in normalized viewport units.
    pub height_norm: f32,
    /// Opacity in `0.08..=1.0`.
    pub alpha: f32,
    /// Highlight flag for crisp active accents.
    pub hot: bool,
    /// Camera-space depth used for painter's-algorithm sorting.
    pub depth: f32,
}

/// Stateless 3D spherical lattice projector matching Round 5 `sphere.js`.
#[derive(Clone, Copy, Debug, Default)]
pub struct SphereProjector;

impl SphereProjector {
    /// Project the 7x7 spherical lattice for `mode` at `time_secs`, sorted
    /// back-to-front by depth.
    pub fn project(mode: SphereMode, time_secs: f32) -> Vec<SphereQuad> {
        let mut out = Vec::with_capacity(49);
        Self::project_into(mode, time_secs, &mut out);
        out
    }

    /// Project into a caller-owned buffer without reallocating across frames.
    pub fn project_into(mode: SphereMode, time_secs: f32, out: &mut Vec<SphereQuad>) {
        out.clear();
        let t = if time_secs.is_finite() {
            time_secs
        } else {
            0.0
        };
        let (yaw, pitch, scale_mod) = mode_kinematics(mode, t);
        let (sin_y, cos_y) = yaw.sin_cos();
        let (sin_p, cos_p) = pitch.sin_cos();
        let lat_f = f32::from(LAT_STEPS);
        let lon_f = f32::from(LON_STEPS);

        for i in 0..LAT_STEPS {
            let v = (f32::from(i) + 0.5) / lat_f;
            let phi = (v - 0.5) * PI * 0.86;
            let (sin_phi, cos_phi) = phi.sin_cos();

            for j in 0..LON_STEPS {
                if (i + j) % 2 != 0 {
                    continue;
                }
                let mut theta = (f32::from(j) / lon_f) * PI * 2.0;
                if mode == SphereMode::Syncing && i % 2 == 1 {
                    theta -= t * 2.2;
                }
                let (mut x0, mut y0, z0) = (cos_phi * theta.sin(), sin_phi, cos_phi * theta.cos());
                apply_position_mod(mode, t, i, j, &mut x0, &mut y0);

                let x1 = x0 * cos_y + z0 * sin_y;
                let z1 = -x0 * sin_y + z0 * cos_y;
                let y2 = y0 * cos_p - z1 * sin_p;
                let z2 = y0 * sin_p + z1 * cos_p;
                if z2 < -0.05 {
                    continue;
                }

                let (energy, hot) = cell_energy(mode, t, i, j, theta, x0, y0, x1, y2, z2);
                let r = RADIUS_NORM * scale_mod;
                let tile_base = (1.0 / 7.5) * scale_mod;
                let depth_scale = 0.42 + 0.58 * z2.max(0.0);
                let fx = (1.0 - x1 * x1).max(0.0).sqrt();
                let fy = (1.0 - y2 * y2).max(0.0).sqrt();

                out.push(SphereQuad {
                    x_norm: (0.5 + x1 * r).clamp(0.0, 1.0),
                    y_norm: (0.5 + y2 * r).clamp(0.0, 1.0),
                    width_norm: (tile_base * depth_scale * (0.45 + 0.55 * fx)).max(0.02),
                    height_norm: (tile_base * depth_scale * (0.45 + 0.55 * fy)).max(0.02),
                    alpha: energy.clamp(0.08, 1.0),
                    hot,
                    depth: z2,
                });
            }
        }
        out.sort_by(|a, b| a.depth.total_cmp(&b.depth));
    }
}

fn mode_kinematics(mode: SphereMode, t: f32) -> (f32, f32, f32) {
    match mode {
        SphereMode::Playing => (
            t * 0.72,
            (t * 0.9).sin() * 0.18,
            0.97 + 0.03 * (t * 2.4).sin(),
        ),
        SphereMode::Searching => (t * 1.55, 0.16 * (t * 1.0).cos(), 1.0),
        SphereMode::Scanning => (t * 1.1, -0.32, 1.0),
        SphereMode::Syncing => (t * 1.25, (t * 1.7).sin() * 0.36, 1.0),
        SphereMode::Transcoding => (t * 1.95, 0.25, 0.88 + 0.14 * (0.5 + 0.5 * (t * 4.5).sin())),
        SphereMode::Analyzing => (t * 0.65, 0.28 * (t * 0.75).sin(), 1.0),
        SphereMode::Exploring => (t * 0.38, 0.14 * (t * 0.3).sin(), 1.0),
        SphereMode::Composing => (
            t * 0.9 + (t * 1.5).sin() * 0.4,
            0.32 * (t * 1.2).cos(),
            0.93 + 0.08 * (t * 2.5).sin(),
        ),
        SphereMode::Offline => (t * 0.32, 0.18, 0.94 + 0.06 * (t * 2.1).sin()),
        SphereMode::Locked => ((t * 0.9).sin() * 0.35, 0.08 * (t * 1.3).cos(), 0.94),
        SphereMode::Drifting => (t * 0.22, 0.24 * (t * 0.26).sin(), 1.04),
        SphereMode::Downloading => (t * 0.6, 0.12, 1.0),
    }
}

fn apply_position_mod(mode: SphereMode, t: f32, i: u8, j: u8, x0: &mut f32, y0: &mut f32) {
    if mode == SphereMode::Offline {
        let split = 0.13 * (0.5 + 0.5 * (t * 2.1).sin());
        *y0 += if *y0 >= 0.0 { split } else { -split };
    } else if mode == SphereMode::Drifting {
        let h1 = pseudo_hash(f32::from(i) * 3.1, f32::from(j) * 5.7) - 0.5;
        let h2 = pseudo_hash(f32::from(i) * 7.3, f32::from(j) * 2.3) - 0.5;
        let drift = 0.18 + 0.10 * (t * 0.9 + h1 * 8.0).sin();
        *x0 += h1 * drift;
        *y0 += h2 * drift;
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "lattice cell lighting depends directly on sphere coordinates and mode"
)]
fn cell_energy(
    mode: SphereMode,
    t: f32,
    i: u8,
    j: u8,
    theta: f32,
    x0: f32,
    y0: f32,
    x1: f32,
    y2: f32,
    z2: f32,
) -> (f32, bool) {
    match mode {
        SphereMode::Playing => {
            let eq = (-(y0 * 2.3).powi(2)).exp();
            let wave = 0.48 + 0.52 * (theta * 3.0 - t * 4.6).sin();
            (
                (z2 * (0.38 + 0.72 * eq * wave)).max(0.14),
                eq * wave > 0.74 && z2 > 0.6,
            )
        }
        SphereMode::Searching => {
            let beam = (theta - t * 3.5).cos().max(0.0).powi(5);
            (
                (z2 * (0.24 + 0.96 * beam)).max(0.12),
                beam > 0.7 && z2 > 0.54,
            )
        }
        SphereMode::Scanning => {
            let band_y = (t * 2.4).sin() * 0.85;
            let band = (-((y0 - band_y) * 4.0).powi(2)).exp();
            (
                (z2 * (0.22 + 0.98 * band)).max(0.14),
                band > 0.74 && z2 > 0.5,
            )
        }
        SphereMode::Syncing => {
            // One even ring and one odd ring so the two highlighted bands counter-rotate.
            let band = if i == 2 || i == 3 { 1.0 } else { 0.3 };
            ((z2 * band).max(0.14), band > 0.9 && z2 > 0.72)
        }
        SphereMode::Transcoding => {
            let pulse = 0.5 + 0.5 * (t * 6.8 - y0.abs() * 5.0).sin();
            (
                (z2 * (0.26 + 0.88 * pulse)).max(0.15),
                pulse > 0.82 && z2 > 0.58,
            )
        }
        SphereMode::Analyzing => {
            let ripple = 0.5 + 0.5 * (x0 * 5.0 + y0 * 5.0 - t * 4.2).sin();
            let twinkle = pseudo_hash(f32::from(i), f32::from(j) + (t * 4.0).floor());
            (
                (z2 * (0.22 + 0.66 * ripple + 0.34 * twinkle)).max(0.14),
                ripple > 0.8 && twinkle > 0.58 && z2 > 0.55,
            )
        }
        SphereMode::Composing => {
            let swirl = 0.5 + 0.5 * (theta * 2.0 + y0 * 4.0 - t * 3.8).sin();
            (
                (z2 * (0.2 + 0.95 * swirl * swirl)).max(0.12),
                swirl > 0.84 && z2 > 0.6,
            )
        }
        SphereMode::Offline => {
            let ping = (t * 2.1).sin().max(0.0).powi(3);
            let rim = if y0.abs() < 0.32 { 1.0 } else { 0.35 };
            (
                (z2 * (0.22 + 0.78 * rim * (0.45 + 0.55 * ping))).max(0.10),
                rim > 0.8 && ping > 0.7 && z2 > 0.55,
            )
        }
        SphereMode::Locked => {
            let diamond = x1.abs() + y2.abs();
            let ring = (-((diamond - 0.52) * 5.2).powi(2)).exp();
            let pulse = 0.7 + 0.3 * (t * 2.4).sin();
            (
                (z2 * (0.2 + 0.85 * ring * pulse)).max(0.12),
                ring > 0.7 && z2 > 0.5,
            )
        }
        SphereMode::Drifting => {
            let spark = 0.5 + 0.5 * (t * 1.4 + f32::from(i) * 2.1 + f32::from(j) * 1.7).sin();
            (
                (z2 * (0.14 + 0.65 * spark)).max(0.08),
                spark > 0.92 && z2 > 0.7,
            )
        }
        SphereMode::Downloading => {
            let drop = (f32::midpoint(y0, 1.0) - (t * 0.85).rem_euclid(1.0)).rem_euclid(1.0);
            let streak = (-((drop - 0.5) * 4.5).powi(2)).exp();
            (
                (z2 * (0.2 + 0.95 * streak)).max(0.12),
                streak > 0.78 && z2 > 0.56,
            )
        }
        SphereMode::Exploring => {
            let light = (x1 * 0.45 - y2 * 0.35 + z2 * 0.82).max(0.0);
            (light.powf(1.25).max(0.12), light > 0.92)
        }
    }
}

fn pseudo_hash(a: f32, b: f32) -> f32 {
    let n = (a * 127.1 + b * 311.7).sin() * 43_758.547;
    n - n.floor()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_twelve_modes_project_finite_bounded_sorted_quads_with_distinct_signatures() {
        let mut signatures = Vec::new();
        for mode in SphereMode::ALL {
            let quads = SphereProjector::project(mode, 1.37);
            assert!(
                quads.len() >= 16,
                "mode {mode:?} produced too few visible tiles: {}",
                quads.len()
            );
            for window in quads.windows(2) {
                assert!(
                    window[0].depth <= window[1].depth,
                    "must sort back-to-front"
                );
            }
            let mut checksum = 0.0_f32;
            for q in &quads {
                assert!(q.x_norm.is_finite() && (0.0..=1.0).contains(&q.x_norm));
                assert!(q.y_norm.is_finite() && (0.0..=1.0).contains(&q.y_norm));
                assert!(q.width_norm.is_finite() && q.width_norm > 0.0);
                assert!(q.height_norm.is_finite() && q.height_norm > 0.0);
                assert!(q.alpha.is_finite() && (0.08..=1.0).contains(&q.alpha));
                checksum += q.x_norm * 3.1 + q.y_norm * 5.7 + q.alpha * 11.3;
            }
            signatures.push((mode, checksum));
        }

        for i in 0..signatures.len() {
            for j in (i + 1)..signatures.len() {
                assert!(
                    (signatures[i].1 - signatures[j].1).abs() > 1e-3,
                    "modes {:?} and {:?} collapsed to identical projection",
                    signatures[i].0,
                    signatures[j].0
                );
            }
        }
    }

    #[test]
    fn syncing_highlighted_rings_counter_rotate() {
        // Sample at t0=0.15 and t1=0.20 (away from the symmetric tie at t=0) so
        // the front-most tile on ring i=2 (even) and ring i=3 (odd) are tracked
        // unambiguously as they rotate in opposite angular directions.
        let t0 = SphereProjector::project(SphereMode::Syncing, 0.15);
        let t1 = SphereProjector::project(SphereMode::Syncing, 0.20);

        let top_front_x = |quads: &[SphereQuad]| -> f32 {
            quads
                .iter()
                .filter(|q| q.y_norm < 0.45 && q.alpha > 0.5 && q.depth > 0.7)
                .max_by(|a, b| a.depth.total_cmp(&b.depth))
                .expect("top ring front tile")
                .x_norm
        };
        let eq_front_x = |quads: &[SphereQuad]| -> f32 {
            quads
                .iter()
                .filter(|q| (q.y_norm - 0.5).abs() < 0.12 && q.alpha > 0.5 && q.depth > 0.7)
                .max_by(|a, b| a.depth.total_cmp(&b.depth))
                .expect("equator ring front tile")
                .x_norm
        };

        let dx_top = top_front_x(&t1) - top_front_x(&t0);
        let dx_eq = eq_front_x(&t1) - eq_front_x(&t0);
        assert!(
            dx_top > 0.0 && dx_eq < 0.0,
            "syncing rings must counter-rotate: dx_top={dx_top}, dx_eq={dx_eq}"
        );
    }
}
