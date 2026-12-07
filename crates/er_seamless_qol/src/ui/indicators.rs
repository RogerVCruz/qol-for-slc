//! Friend markers: world-to-screen projection and drawing.

use hudhook::imgui::{ImColor32, Ui};

use crate::game::{Camera, Player, Snapshot, Vec3};
use crate::settings::Indicators;

/// Markers sit this far above a character's feet (meters, Y is up).
const HEAD_HEIGHT: f32 = 1.9;
/// Off-screen arrows stay this far inside the screen edge (pixels).
const EDGE_MARGIN: f32 = 56.0;

/// Session-only check options. Not persisted.
#[derive(Debug, Default, Clone, Copy)]
pub struct Calibration {
    /// Also mark the local player, to check that markers line up.
    pub mark_self: bool,
    /// Also highlight the local player on the world map.
    pub mark_self_on_map: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Projected {
    OnScreen([f32; 2]),
    /// Unit direction from the screen center, in screen space (y down).
    OffScreen([f32; 2]),
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn distance(a: Vec3, b: Vec3) -> f32 {
    let d = sub(a, b);
    dot(d, d).sqrt()
}

/// Project world point `p` for a camera and a screen of `size` pixels.
/// Conventions (rows right/up/forward/position, Y up) verified in game on
/// 2026-11-04, solo and with a friend.
pub fn project(cam: &Camera, p: Vec3, size: [f32; 2]) -> Projected {
    let d = sub(p, cam.position);
    let x = dot(d, cam.right);
    let y = dot(d, cam.up);
    let z = dot(d, cam.forward);
    // Some builds may store degrees; anything above pi cannot be radians.
    let fov = if cam.fov > std::f32::consts::PI { cam.fov.to_radians() } else { cam.fov };
    let tan_half = (fov * 0.5).tan().max(1e-3);
    let aspect = if size[1] > 0.0 { size[0] / size[1] } else { 16.0 / 9.0 };
    let near = cam.near.clamp(0.01, 1.0);

    if z > near {
        let nx = x / (z * tan_half * aspect);
        let ny = y / (z * tan_half);
        if nx.abs() <= 1.0 && ny.abs() <= 1.0 {
            return Projected::OnScreen([(nx + 1.0) * 0.5 * size[0], (1.0 - ny) * 0.5 * size[1]]);
        }
        return Projected::OffScreen(normalize([nx, -ny]));
    }
    // Behind the camera: point the arrow the way the friend actually is.
    Projected::OffScreen(normalize([x, -y]))
}

fn normalize(v: [f32; 2]) -> [f32; 2] {
    let len = (v[0] * v[0] + v[1] * v[1]).sqrt();
    if len < 1e-6 { [0.0, 1.0] } else { [v[0] / len, v[1] / len] }
}

/// Where an arrow pointing in `dir` meets the inset screen border.
pub fn edge_point(dir: [f32; 2], size: [f32; 2]) -> [f32; 2] {
    let half = [(size[0] * 0.5 - EDGE_MARGIN).max(1.0), (size[1] * 0.5 - EDGE_MARGIN).max(1.0)];
    let tx = if dir[0].abs() > 1e-6 { half[0] / dir[0].abs() } else { f32::INFINITY };
    let ty = if dir[1].abs() > 1e-6 { half[1] / dir[1].abs() } else { f32::INFINITY };
    let t = tx.min(ty);
    [size[0] * 0.5 + dir[0] * t, size[1] * 0.5 + dir[1] * t]
}

pub fn format_distance(meters: f32, cfg: &Indicators) -> String {
    format!("{:.0} {}", meters * cfg.units.per_meter(), cfg.units.suffix())
}

/// Draw markers for this frame.
pub fn draw(ui: &Ui, snap: &Snapshot, cfg: &Indicators, cal: Calibration) {
    if !cfg.enabled {
        return;
    }
    let (Some(cam), Some(local)) = (snap.camera.as_ref(), snap.local.as_ref()) else { return };
    let size = ui.io().display_size;
    let list = ui.get_background_draw_list();
    let color = ImColor32::from(cfg.color);
    let shadow = ImColor32::from_rgba(0, 0, 0, 200);

    // A friend in another area has no position in our world to point at.
    let mut targets: Vec<&Player> = snap.others.iter().filter(|p| crate::teleport::frame_of(snap, p) != crate::teleport::Frame::Other).collect();
    if cal.mark_self {
        targets.push(local);
    }
    for p in targets {
        let meters = distance(p.position, local.position);
        if meters > cfg.max_range_m {
            continue;
        }
        let label = if cfg.show_names { format!("{}  {}", p.name, format_distance(meters, cfg)) } else { format_distance(meters, cfg) };
        let head = [p.position[0], p.position[1] + HEAD_HEIGHT, p.position[2]];
        match project(cam, head, size) {
            Projected::OnScreen([x, y]) => {
                list.add_circle([x, y], 7.0, shadow).filled(true).build();
                list.add_circle([x, y], 5.0, color).filled(true).build();
                let w = ui.calc_text_size(&label)[0];
                let at = [x - w * 0.5, y - 26.0];
                list.add_text([at[0] + 1.0, at[1] + 1.0], shadow, &label);
                list.add_text(at, color, &label);
            },
            Projected::OffScreen(dir) => {
                if !cfg.offscreen_arrows {
                    continue;
                }
                let [cx, cy] = edge_point(dir, size);
                let (tip, side) = ([cx + dir[0] * 16.0, cy + dir[1] * 16.0], [-dir[1] * 10.0, dir[0] * 10.0]);
                let (a, b) = ([cx + side[0], cy + side[1]], [cx - side[0], cy - side[1]]);
                list.add_triangle(tip, a, b, shadow).filled(true).thickness(3.0).build();
                list.add_triangle(tip, a, b, color).filled(true).build();
                let w = ui.calc_text_size(&label)[0];
                let at = [(cx - dir[0] * 22.0 - w * 0.5).clamp(4.0, size[0] - w - 4.0), (cy - dir[1] * 22.0 - 8.0).clamp(4.0, size[1] - 20.0)];
                list.add_text([at[0] + 1.0, at[1] + 1.0], shadow, &label);
                list.add_text(at, color, &label);
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Camera at the origin looking down +Z, Y up, X right, 90° vertical fov.
    fn cam() -> Camera {
        Camera {
            right: [1.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            forward: [0.0, 0.0, 1.0],
            position: [0.0, 0.0, 0.0],
            fov: std::f32::consts::FRAC_PI_2,
            aspect: 1.0,
            near: 0.1,
        }
    }
    const SCREEN: [f32; 2] = [1000.0, 1000.0];

    #[test]
    fn point_ahead_lands_in_the_center() {
        assert_eq!(project(&cam(), [0.0, 0.0, 10.0], SCREEN), Projected::OnScreen([500.0, 500.0]));
    }

    #[test]
    fn right_and_up_map_to_screen_right_and_up() {
        // Halfway to the edge in both directions at 90° fov.
        let Projected::OnScreen([x, y]) = project(&cam(), [5.0, 5.0, 10.0], SCREEN) else { panic!() };
        assert!((x - 750.0).abs() < 0.01 && (y - 250.0).abs() < 0.01, "{x} {y}");
    }

    #[test]
    fn points_outside_or_behind_give_edge_directions() {
        assert_eq!(project(&cam(), [100.0, 0.0, 10.0], SCREEN), Projected::OffScreen([1.0, 0.0]));
        // Behind and to the left: the arrow points left.
        assert_eq!(project(&cam(), [-3.0, 0.0, -10.0], SCREEN), Projected::OffScreen([-1.0, 0.0]));
    }

    #[test]
    fn fov_in_degrees_is_accepted() {
        let mut c = cam();
        c.fov = 90.0;
        assert_eq!(project(&c, [0.0, 0.0, 10.0], SCREEN), Projected::OnScreen([500.0, 500.0]));
    }

    #[test]
    fn edge_point_stays_inside_the_margin() {
        let [x, y] = edge_point([1.0, 0.0], SCREEN);
        assert_eq!((x, y), (1000.0 - EDGE_MARGIN, 500.0));
        let [_, y] = edge_point([0.0, -1.0], SCREEN);
        assert_eq!(y, EDGE_MARGIN);
    }
}
