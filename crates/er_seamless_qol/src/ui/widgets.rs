//! Small shared UI helpers.

use hudhook::imgui::{StyleColor, Ui};

use crate::guide::Block;

pub const ACCENT: [f32; 4] = [0.55, 0.80, 1.00, 1.0];
pub const WARN: [f32; 4] = [1.00, 0.76, 0.30, 1.0];
pub const ERROR: [f32; 4] = [1.00, 0.45, 0.40, 1.0];

/// The `(?)` marker after an option, with a wrapped tooltip on hover.
pub fn help(ui: &Ui, text: &str) {
    ui.same_line();
    ui.text_disabled("(?)");
    if ui.is_item_hovered() {
        ui.tooltip(|| {
            let _wrap = ui.push_text_wrap_pos_with_pos(ui.current_font_size() * 28.0);
            ui.text(text);
        });
    }
}

/// Wrapped text in a color.
pub fn colored_wrapped(ui: &Ui, color: [f32; 4], text: &str) {
    let _c = ui.push_style_color(StyleColor::Text, color);
    ui.text_wrapped(text);
}

/// The Seamless-only warning shown at the top of several tabs.
pub fn seamless_only_warning(ui: &Ui) {
    colored_wrapped(
        ui,
        WARN,
        "Seamless Co-op only. Use this mod only in a game started with ersc_launcher.exe, never with official online play.",
    );
}

/// Render parsed guide blocks.
pub fn blocks(ui: &Ui, blocks: &[Block]) {
    for b in blocks {
        match b {
            Block::Heading(t) => {
                ui.spacing();
                ui.text_colored(ACCENT, t);
            },
            Block::Para(t) => ui.text_wrapped(t),
            Block::Bullet(t) => {
                ui.bullet();
                ui.same_line();
                ui.text_wrapped(t);
            },
            Block::Numbered(n, t) => {
                ui.text(format!("{n}."));
                ui.same_line();
                ui.text_wrapped(t);
            },
            Block::Note(t) => colored_wrapped(ui, WARN, t),
        }
    }
}
