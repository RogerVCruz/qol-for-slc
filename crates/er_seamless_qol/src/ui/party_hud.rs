//! Party HUD: a small click-through panel with each party member's HP and FP.

use hudhook::imgui::{Condition, ProgressBar, StyleColor, Ui};

use super::indicators::format_distance;
use super::widgets::ERROR;
use crate::game::{Player, Snapshot};
use crate::settings::{Corner, Indicators, PartyHud};

const HP_COLOR: [f32; 4] = [0.78, 0.16, 0.16, 1.0];
const FP_COLOR: [f32; 4] = [0.22, 0.42, 0.90, 1.0];

/// `shift_for_hint`: the corner hint occupies the same corner, so move down
/// (or up, for bottom corners) to stay clear of it.
pub fn draw(ui: &Ui, snap: &Snapshot, cfg: &PartyHud, ind: &Indicators, shift_for_hint: bool) {
    if !cfg.enabled {
        return;
    }
    let Some(local) = snap.local.as_ref() else { return };
    let mut members: Vec<&Player> = Vec::new();
    if cfg.show_self {
        members.push(local);
    }
    members.extend(snap.others.iter());
    if members.is_empty() {
        return;
    }

    let font = ui.current_font_size();
    let [w, h] = ui.io().display_size;
    let m = 12.0;
    let shift = if shift_for_hint { font * 4.5 } else { 0.0 };
    let (pos, pivot) = match cfg.corner {
        Corner::TopLeft => ([m, m + shift], [0.0, 0.0]),
        Corner::TopRight => ([w - m, m + shift], [1.0, 0.0]),
        Corner::BottomLeft => ([m, h - m - shift], [0.0, 1.0]),
        Corner::BottomRight => ([w - m, h - m - shift], [1.0, 1.0]),
    };

    ui.window("##er_qol_party_hud")
        .position(pos, Condition::Always)
        .position_pivot(pivot)
        .no_decoration()
        .no_inputs()
        .no_nav()
        .always_auto_resize(true)
        .bg_alpha(0.35)
        .focus_on_appearing(false)
        .bring_to_front_on_focus(false)
        .save_settings(false)
        .build(|| {
            let bar_w = font * 12.0;
            for (i, p) in members.iter().enumerate() {
                if i > 0 {
                    ui.spacing();
                }
                if p.is_down() {
                    ui.text_colored(ERROR, format!("{}  DOWN", p.name));
                } else {
                    ui.text(&p.name);
                }
                if cfg.show_distance && p.id != local.id {
                    ui.same_line();
                    match crate::teleport::friend_distance(snap, p) {
                        Some(m) if crate::teleport::frame_of(snap, p) == crate::teleport::Frame::Other => ui.text_disabled(format!("{}, other area", format_distance(m, ind))),
                        Some(m) => ui.text_disabled(format_distance(m, ind)),
                        None => ui.text_disabled("other area"),
                    }
                }
                match p.hp {
                    Some((cur, max)) => bar(ui, cur, max, HP_COLOR, bar_w, font),
                    None => ui.text_disabled("HP unknown"),
                }
                if cfg.show_fp
                    && let Some((cur, max)) = p.fp
                {
                    bar(ui, cur, max, FP_COLOR, bar_w, font);
                }
            }
        });
}

fn bar(ui: &Ui, cur: i32, max: i32, color: [f32; 4], width: f32, font: f32) {
    let _c = ui.push_style_color(StyleColor::PlotHistogram, color);
    let fraction = if max > 0 { (cur.max(0) as f32 / max as f32).clamp(0.0, 1.0) } else { 0.0 };
    ProgressBar::new(fraction).overlay_text(format!("{} / {max}", cur.max(0))).size([width, font * 1.05]).build(ui);
}
