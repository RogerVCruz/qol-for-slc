//! Friend highlights on the game's world map screen.

use hudhook::imgui::{DrawListMut, ImColor32, Ui};

use crate::game::Snapshot;
use crate::game::worldmap::MapView;
use crate::settings::{Indicators, WorldMapMarkers};
use crate::teleport;

/// Arrows stay this far inside the map's visible area (pixels).
const EDGE_MARGIN: f32 = 48.0;

/// One thing to highlight, in map coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct Marker {
    pub label: String,
    pub at: [f32; 2],
    pub is_you: bool,
}

/// Friends the map can place: friends with a known map position (physics
/// checked against the map), then remote players on the map no friend
/// accounts for (a friend in another area whose name we cannot tell).
pub fn markers(snap: &Snapshot, mark_self: bool) -> Vec<Marker> {
    let mut out = Vec::new();
    for f in &snap.others {
        if let Some(at) = teleport::friend_map_position(snap, f) {
            out.push(Marker { label: f.name.clone(), at, is_you: false });
        }
    }
    for (i, at) in teleport::unclaimed_remotes(snap).into_iter().enumerate() {
        if !out.iter().any(|m| m.at == at) {
            out.push(Marker { label: if i == 0 { "Party member".to_owned() } else { format!("Party member {}", i + 1) }, at, is_you: false });
        }
    }
    if mark_self && let Some(at) = snap.map.as_ref().and_then(|m| m.local) {
        out.push(Marker { label: "You".to_owned(), at, is_you: true });
    }
    out
}

fn dist2(a: [f32; 2], b: [f32; 2]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

/// Where a ray from the view's center toward `p` leaves the inset view rectangle.
pub fn edge_point(view: &MapView, p: [f32; 2]) -> ([f32; 2], [f32; 2]) {
    let c = [(view.clip_min[0] + view.clip_max[0]) * 0.5, (view.clip_min[1] + view.clip_max[1]) * 0.5];
    let half = [((view.clip_max[0] - view.clip_min[0]) * 0.5 - EDGE_MARGIN).max(1.0), ((view.clip_max[1] - view.clip_min[1]) * 0.5 - EDGE_MARGIN).max(1.0)];
    let d = [p[0] - c[0], p[1] - c[1]];
    let len = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-6);
    let dir = [d[0] / len, d[1] / len];
    let tx = if dir[0].abs() > 1e-6 { half[0] / dir[0].abs() } else { f32::INFINITY };
    let ty = if dir[1].abs() > 1e-6 { half[1] / dir[1].abs() } else { f32::INFINITY };
    let t = tx.min(ty);
    ([c[0] + dir[0] * t, c[1] + dir[1] * t], dir)
}

fn inside(view: &MapView, p: [f32; 2]) -> bool {
    (view.clip_min[0]..=view.clip_max[0]).contains(&p[0]) && (view.clip_min[1]..=view.clip_max[1]).contains(&p[1])
}

fn label(list: &DrawListMut, ui: &Ui, at: [f32; 2], color: ImColor32, text: &str) {
    let [w, h] = ui.calc_text_size(text);
    let pad = 4.0;
    let top_left = [at[0] - w * 0.5 - pad, at[1] - h - pad];
    list.add_rect(top_left, [at[0] + w * 0.5 + pad, at[1] + pad * 0.5], ImColor32::from_rgba(0, 0, 0, 170)).filled(true).rounding(4.0).build();
    list.add_text([at[0] - w * 0.5, at[1] - h - pad * 0.25], color, text);
}

/// Draw the highlights for this frame. `t` is seconds since start, for the pulse.
pub fn draw(ui: &Ui, snap: &Snapshot, cfg: &WorldMapMarkers, ind: &Indicators, view: &MapView, mark_self: bool, t: f32) {
    if !cfg.enabled {
        return;
    }
    let list = ui.get_foreground_draw_list();
    let color = ImColor32::from(cfg.color);
    let [r, g, b, _] = cfg.color;
    let shadow = ImColor32::from_rgba(0, 0, 0, 200);
    let you = snap.map.as_ref().and_then(|m| m.local);
    let scale = cfg.size.clamp(0.5, 3.0);

    for m in markers(snap, mark_self) {
        let text = match (cfg.show_names, you.filter(|_| !m.is_you)) {
            (true, Some(y)) => format!("{}  {}", m.label, crate::ui::indicators::format_distance(dist2(m.at, y), ind)),
            (true, None) => m.label.clone(),
            (false, Some(y)) => crate::ui::indicators::format_distance(dist2(m.at, y), ind),
            (false, None) => String::new(),
        };
        let s = view.to_screen(m.at);
        if inside(view, s) {
            // Pulsing ring, then a solid ring and a dot with a dark outline.
            if cfg.pulse {
                let phase = (t * 1.2).fract();
                let rad = (12.0 + 30.0 * phase) * scale;
                let alpha = ((1.0 - phase) * 230.0) as u8;
                list.add_circle(s, rad, ImColor32::from_rgba_f32s(r, g, b, alpha as f32 / 255.0)).thickness(3.0 * scale).num_segments(40).build();
            }
            list.add_circle(s, 13.0 * scale, shadow).thickness(5.0 * scale).num_segments(32).build();
            list.add_circle(s, 13.0 * scale, color).thickness(2.5 * scale).num_segments(32).build();
            list.add_circle(s, 5.0 * scale, shadow).filled(true).build();
            list.add_circle(s, 3.5 * scale, color).filled(true).build();
            if !text.is_empty() {
                label(&list, ui, [s[0], s[1] - 18.0 * scale], color, &text);
            }
        } else if cfg.edge_arrows {
            let (e, dir) = edge_point(view, s);
            let tip = [e[0] + dir[0] * 18.0 * scale, e[1] + dir[1] * 18.0 * scale];
            let side = [-dir[1] * 11.0 * scale, dir[0] * 11.0 * scale];
            let (a, bb) = ([e[0] + side[0], e[1] + side[1]], [e[0] - side[0], e[1] - side[1]]);
            list.add_triangle(tip, a, bb, shadow).filled(true).build();
            list.add_triangle(tip, a, bb, color).thickness(2.0).build();
            let inner = [e[0] + side[0] * 0.6 + dir[0] * 4.0, e[1] + side[1] * 0.6 + dir[1] * 4.0];
            let inner2 = [e[0] - side[0] * 0.6 + dir[0] * 4.0, e[1] - side[1] * 0.6 + dir[1] * 4.0];
            list.add_triangle([e[0] + dir[0] * 14.0 * scale, e[1] + dir[1] * 14.0 * scale], inner, inner2, color).filled(true).build();
            if !text.is_empty() {
                // Keep the label clear of the arrow: step inward by half its box.
                let [w, h] = ui.calc_text_size(&text);
                let reach = dir[0].abs() * (w * 0.5 + 6.0) + dir[1].abs() * (h * 0.5 + 6.0) + 14.0 * scale;
                let at = [e[0] - dir[0] * reach, e[1] - dir[1] * reach + h * 0.5];
                label(&list, ui, at, color, &text);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::worldmap::WorldMap;
    use crate::game::{Player, chr_type};

    fn view() -> MapView {
        MapView { center: [1000.0, 1000.0], px_per_unit: 2.0, screen_center: [960.0, 540.0], clip_min: [0.0, 0.0], clip_max: [1920.0, 1080.0] }
    }

    #[test]
    fn map_to_screen_and_edges() {
        let v = view();
        assert_eq!(v.to_screen([1000.0, 1000.0]), [960.0, 540.0]);
        assert_eq!(v.to_screen([1010.0, 990.0]), [980.0, 520.0]);
        let (e, dir) = edge_point(&v, [5000.0, 540.0]);
        assert_eq!(dir, [1.0, 0.0]);
        assert_eq!(e, [1920.0 - EDGE_MARGIN, 540.0]);
    }

    #[test]
    fn friends_get_names_and_strangers_get_numbers() {
        let mut local = Player { id: 1, name: "me".into(), position: [0.0; 3], hp: None, fp: None, chr_type: Some(chr_type::LOCAL), map_id: Some(0x3C2C_2400), block_position: None };
        local.position = [0.0, 0.0, 0.0];
        let friend = Player { id: 2, name: "mdl".into(), position: [10.0, 0.0, 20.0], ..local.clone() };
        let snap = Snapshot {
            local: Some(local),
            others: vec![friend],
            camera: None,
            map: Some(WorldMap { local: Some([100.0, 100.0]), remotes: vec![[110.0, 80.0], [3000.0, 3000.0]], remote_pages: vec![], zoom_step: None }),
            problem: None,
        };
        let m = markers(&snap, true);
        assert_eq!(m.len(), 3, "{m:?}");
        assert_eq!((m[0].label.as_str(), m[0].at), ("mdl", [110.0, 80.0]));
        assert_eq!(m[1].label, "Party member");
        assert!(m[2].is_you);
    }
}
