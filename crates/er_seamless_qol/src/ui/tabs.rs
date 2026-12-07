//! Contents of the five menu tabs.

use hudhook::imgui::{TreeNodeFlags, Ui};

use super::indicators::{self, Calibration};
use super::walkthrough::Walkthrough;
use super::widgets::{self, ERROR, WARN};
use std::time::Instant;

use crate::game::{self, Discovered, Snapshot, chr_type};
use crate::guide;
use crate::paths::Paths;
use crate::settings::{
    self, Corner, HOTKEYS, Indicators, LoadOutcome, MAP_MARKER_SIZE, MAX_RANGE_M, PartyHud, SettingsStore, Teleport as TeleportSettings, UI_SCALE_RANGE,
    Units, WorldMapMarkers,
};

pub fn party(ui: &Ui, cfg: &mut PartyHud, snap: &Snapshot, ind: &Indicators) {
    ui.checkbox("Show party HUD", &mut cfg.enabled);
    widgets::help(ui, "A small panel in a screen corner with each party member's name, HP and FP. It is click-through, so it never gets in the way.");
    ui.disabled(!cfg.enabled, || {
        ui.checkbox("Include myself", &mut cfg.show_self);
        widgets::help(ui, "Also list your own character at the top of the HUD.");
        ui.checkbox("Show FP bars", &mut cfg.show_fp);
        widgets::help(ui, "Show a blue FP bar under each HP bar.");
        ui.checkbox("Show distance", &mut cfg.show_distance);
        widgets::help(ui, "Show how far away each party member is, in the units chosen in the Indicators tab.");
        let mut c = Corner::ALL.iter().position(|c| *c == cfg.corner).unwrap_or(1);
        let labels: Vec<&str> = Corner::ALL.iter().map(|c| c.label()).collect();
        if ui.combo_simple_string("HUD corner", &mut c, &labels) {
            cfg.corner = Corner::ALL[c];
        }
        widgets::help(ui, "Which screen corner the HUD uses. If it shares a corner with the 'loaded' hint, it moves out of the hint's way.");
    });

    ui.spacing();
    ui.separator();
    ui.text("Party members loaded near you");
    widgets::help(ui, "Only players the game has loaded near you are listed. A friend in another area or dungeon does not appear.");
    match snap.local.as_ref() {
        None => ui.text_disabled("Your character is not loaded."),
        Some(_) if snap.others.is_empty() => ui.text_disabled("Nobody else is loaded near you right now."),
        Some(local) => {
            for p in &snap.others {
                let hp = p.hp.map_or("HP ?".to_owned(), |(h, m)| format!("HP {}/{m}", h.max(0)));
                let down = if p.is_down() { "  DOWN" } else { "" };
                ui.bullet_text(format!("{}  {}  {hp}{down}", p.name, indicators::format_distance(indicators::distance(p.position, local.position), ind)));
            }
        },
    }
    ui.spacing();
    ui.text_disabled("Not shown yet: status effects, and who is in a boss fight.");
    widgets::seamless_only_warning(ui);
}

/// What the Teleport tab asks the overlay to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TeleportAction {
    None,
    /// Show the "Teleport to X?" confirmation for this player.
    Ask(usize),
    /// Teleport to this player now.
    Go(usize),
    Cancel,
}

pub fn teleport(
    ui: &Ui,
    snap: &Snapshot,
    cfg: &mut TeleportSettings,
    ind: &Indicators,
    pending: Option<usize>,
    last: Option<Instant>,
    busy: Option<&str>,
) -> TeleportAction {
    use crate::teleport::{Blocked, check, plan_far};
    let mut action = TeleportAction::None;
    widgets::colored_wrapped(
        ui,
        widgets::ACCENT,
        "Moves you next to a friend, wherever they are. Up to 350 m away in the same area you are moved straight there. Farther away, or in another area (a dungeon, cave, catacomb, the underground), you warp to the Site of Grace nearest them, with a loading screen, and are then moved next to them.",
    );
    ui.spacing();
    ui.checkbox("Ask before teleporting", &mut cfg.confirm);
    widgets::help(ui, "Show a Yes/No question before moving you, so a misclick never teleports you.");
    ui.separator();

    let now = Instant::now();
    match snap.local.as_ref() {
        _ if busy.is_some() => ui.text_colored(WARN, format!("Teleporting to {}...", busy.unwrap_or_default())),
        None => ui.text_disabled("Your character is not loaded."),
        Some(_) if snap.others.is_empty() => ui.text_disabled("Nobody else is loaded near you right now."),
        Some(local) => {
            for p in &snap.others {
                let meters = indicators::distance(p.position, local.position);
                ui.text(format!("{}  {}", p.name, indicators::format_distance(meters, ind)));
                if p.is_down() {
                    ui.same_line();
                    ui.text_colored(ERROR, "DOWN");
                }
                // Near move, or else the far route through a Site of Grace.
                let (allowed, far) = match check(snap, p, last, now) {
                    Err(Blocked::TooFar(_) | Blocked::OtherArea) => match plan_far(snap, p, last, now) {
                        Ok(plan) => (Ok(()), Some(plan)),
                        Err(why) => (Err(why), None),
                    },
                    other => (other, None),
                };
                if let Some(plan) = far {
                    ui.text_disabled(format!(
                        "  via the Site of Grace nearest them ({}, {} from them)",
                        crate::teleport::map_name(plan.grace.map),
                        indicators::format_distance(plan.grace_to_friend, ind)
                    ));
                }
                if pending == Some(p.id) && allowed.is_ok() {
                    ui.text(format!("Teleport to {}?", p.name));
                    ui.same_line();
                    if ui.button(format!("Yes##tp_yes_{}", p.id)) {
                        action = TeleportAction::Go(p.id);
                    }
                    ui.same_line();
                    if ui.button(format!("No##tp_no_{}", p.id)) {
                        action = TeleportAction::Cancel;
                    }
                } else {
                    ui.disabled(allowed.is_err(), || {
                        if ui.button(format!("Teleport##tp_{}", p.id)) {
                            action = if cfg.confirm { TeleportAction::Ask(p.id) } else { TeleportAction::Go(p.id) };
                        }
                    });
                    if let Err(why) = allowed {
                        ui.same_line();
                        ui.text_disabled(why.reason());
                    }
                }
                ui.spacing();
            }
        },
    }
    ui.separator();
    widgets::colored_wrapped(ui, WARN, "Get off Torrent before teleporting, and do not teleport into a boss arena or past a fog wall.");
    widgets::seamless_only_warning(ui);
    action
}

pub fn indicators(
    ui: &Ui,
    ind: &mut Indicators,
    map: &mut WorldMapMarkers,
    snap: &Snapshot,
    found: &Discovered,
    cal: &mut Calibration,
    view: Option<game::worldmap::MapView>,
) {
    ui.checkbox("Show friend markers", &mut ind.enabled);
    widgets::help(ui, "Shows a marker over each party member with their distance. Turn it off to hide all markers and arrows.");

    ui.disabled(!ind.enabled, || {
        ui.color_edit4("Marker color", &mut ind.color);
        widgets::help(ui, "Color of the markers, names and off-screen arrows. Click the swatch to pick a color.");

        let unit = ind.units;
        let factor = unit.per_meter();
        let mut range = ind.max_range_m * factor;
        let format = format!("%.0f {}", unit.suffix());
        if ui
            .slider_config("Max range", MAX_RANGE_M.0 * factor, MAX_RANGE_M.1 * factor)
            .display_format(format.as_str())
            .build(&mut range)
        {
            ind.max_range_m = (range / factor).clamp(MAX_RANGE_M.0, MAX_RANGE_M.1);
        }
        widgets::help(ui, "Friends further away than this get no marker. Ctrl+click the slider to type an exact value.");

        let mut idx = Units::ALL.iter().position(|u| *u == ind.units).unwrap_or(0);
        let labels: Vec<&str> = Units::ALL.iter().map(|u| u.label()).collect();
        if ui.combo_simple_string("Distance units", &mut idx, &labels) {
            ind.units = Units::ALL[idx];
        }
        widgets::help(ui, "Show distances in meters or feet.");

        ui.checkbox("Off-screen arrows", &mut ind.offscreen_arrows);
        widgets::help(ui, "Shows an arrow at the edge of the screen pointing to friends who are behind you or out of view.");

        ui.checkbox("Show names", &mut ind.show_names);
        widgets::help(ui, "Shows the player's name above their marker.");
    });

    ui.spacing();
    ui.text_disabled("Seamless Co-op's own overhead names (overhead_player_display in ersc_settings.ini) are separate from these markers.");

    ui.spacing();
    ui.separator();
    ui.text("World map");
    ui.checkbox("Highlight friends on the world map", &mut map.enabled);
    widgets::help(
        ui,
        "While the world map is open, each party member gets a pulsing ring with their name and distance, so you can spot them at a glance. \
         A friend outside the part of the map you are looking at gets an arrow at the map's edge pointing to them. Works in every area, dungeons included.",
    );
    ui.disabled(!map.enabled, || {
        ui.color_edit4("Highlight color", &mut map.color);
        widgets::help(ui, "Color of the rings, names and arrows on the world map.");
        ui.checkbox("Names and distance##map", &mut map.show_names);
        widgets::help(ui, "Show each friend's name and how far they are from you next to their ring.");
        ui.checkbox("Arrows at the map edge", &mut map.edge_arrows);
        widgets::help(ui, "Point to friends who are outside the visible part of the map.");
        ui.checkbox("Pulse", &mut map.pulse);
        widgets::help(ui, "An animated ring that grows out of each highlight, to catch the eye.");
        ui.slider_config("Highlight size", MAP_MARKER_SIZE.0, MAP_MARKER_SIZE.1).display_format("%.1fx").build(&mut map.size);
        widgets::help(ui, "Size of the rings and arrows. Ctrl+click the slider to type a value.");
    });

    ui.spacing();
    if ui.collapsing_header("Diagnostics", TreeNodeFlags::empty()) {
        diagnostics(ui, snap, found, cal, ind, view);
    }
}

fn diagnostics(ui: &Ui, snap: &Snapshot, found: &Discovered, cal: &mut Calibration, ind: &Indicators, view: Option<game::worldmap::MapView>) {
    let yes_no = |b: bool| if b { "yes" } else { "no" };
    if let Some(e) = game::resolve_error() {
        widgets::colored_wrapped(ui, ERROR, &format!("Game data unavailable: {e}"));
    }
    if let Some(p) = snap.problem {
        widgets::colored_wrapped(ui, WARN, &format!("Status: {p}"));
    }
    ui.text(format!("Local player: {}", snap.local.as_ref().map_or("not found".to_owned(), |p| p.name.clone())));
    ui.text(format!("Other players loaded: {}", snap.others.len()));
    let describe = |p: &game::Player| {
        let t = p.chr_type.map_or("type ?".to_owned(), |t| format!("{} ({t})", chr_type::name(t)));
        let map = p.map_id.map_or("map ?".to_owned(), crate::teleport::map_name);
        format!("{t}, {map}")
    };
    if let Some(l) = snap.local.as_ref() {
        ui.text_disabled(format!("  you: {}", describe(l)));
    }
    for p in &snap.others {
        let d = snap.local.as_ref().map(|l| indicators::format_distance(indicators::distance(p.position, l.position), ind));
        let hp = p.hp.map_or(String::new(), |(h, m)| format!("  HP {h}/{m}"));
        ui.bullet_text(format!("{}  {}{hp}", p.name, d.unwrap_or_default()));
        ui.text_disabled(format!("    {}", describe(p)));
    }
    match (&snap.camera, &snap.local) {
        (Some(c), Some(l)) => {
            ui.text(format!(
                "Camera: fov {:.3}, {:.1} m from your character",
                c.fov,
                indicators::distance(c.position, l.position)
            ));
            widgets::help(ui, "A camera a few meters from your character means the camera data is read correctly. Far away (hundreds of meters) means it is not.");
        },
        (Some(c), None) => ui.text(format!("Camera: fov {:.3}", c.fov)),
        (None, _) => ui.text("Camera: not found"),
    }
    ui.text_disabled(format!(
        "Found offsets: chr_cam {}, player_game_data {}",
        found.chr_cam.map_or("-".to_owned(), |o| format!("+{o:#x}")),
        found.player_game_data.map_or("-".to_owned(), |o| format!("+{o:#x}"))
    ));

    match &snap.map {
        Some(m) => {
            ui.text(format!(
                "World map: you at {}, {} other player(s) on it",
                m.local.map_or("?".to_owned(), |p| format!("({:.0}, {:.0})", p[0], p[1])),
                m.remotes.len()
            ));
            for (p, (page, shown)) in m.remotes.iter().zip(&m.remote_pages) {
                ui.text_disabled(format!("    player on the map at ({:.0}, {:.0}), page {page}{}", p[0], p[1], if *shown { ", shown" } else { "" }));
            }
            for f in &snap.others {
                let frame = match crate::teleport::frame_of(snap, f) {
                    crate::teleport::Frame::Same => "same area",
                    crate::teleport::Frame::Other => "another area",
                    crate::teleport::Frame::Unknown => "not checked",
                };
                let at = crate::teleport::friend_map_position(snap, f).map_or("?".to_owned(), |p| format!("({:.0}, {:.0})", p[0], p[1]));
                ui.text_disabled(format!("    {}: {frame}, on the map at {at}", f.name));
            }
        },
        None => ui.text("World map: data not found"),
    }
    match view {
        Some(v) => ui.text_disabled(format!(
            "Map screen open: center ({:.0}, {:.0}), {:.3} px per m",
            v.center[0], v.center[1], v.px_per_unit
        )),
        None => ui.text_disabled("Map screen: closed"),
    }

    ui.spacing();
    ui.checkbox("Mark my own character", &mut cal.mark_self);
    widgets::help(ui, "Puts a marker above your own character, to check that markers line up. It should float just above your head. Not saved.");
    ui.checkbox("Mark me on the world map", &mut cal.mark_self_on_map);
    widgets::help(ui, "Also highlights your own position on the world map, to check that the highlights line up with the game's map. Not saved.");
    ui.text_disabled(format!("Game data loaded: {}", yes_no(game::resolved().is_some())));

    ui.spacing();
    let mut research = game::probe::is_enabled();
    if ui.checkbox("Map research mode", &mut research) {
        game::probe::set_enabled(research);
    }
    widgets::help(
        ui,
        "Development aid for showing friends and drawings on the game's world map. While on, it records how the map stores its position and zoom in er_seamless_qol.log. \
         Turn it on, open the world map, pan and zoom for about 20 seconds, close the map and turn it off. It only reads game memory. Not saved.",
    );
    if research {
        ui.same_line();
        ui.text_colored(WARN, "recording");
    }
}

/// Settings tab. Returns a status message to show, if any.
pub fn settings(ui: &Ui, store: &mut SettingsStore, paths: &Paths, update_status: Option<&str>) -> Option<String> {
    let mut status = None;

    if let Some(err) = store.load_error.clone() {
        widgets::colored_wrapped(
            ui,
            ERROR,
            &format!(
                "The settings file could not be read, so the defaults are in use. \
                 Your file is left as it is until you press Save.\n{err}"
            ),
        );
        ui.separator();
    }

    let g = &mut store.current.general;

    let mut idx = HOTKEYS.iter().position(|(n, _)| *n == g.menu_hotkey).unwrap_or(0);
    let names: Vec<&str> = HOTKEYS.iter().map(|(n, _)| *n).collect();
    if ui.combo_simple_string("Menu hotkey", &mut idx, &names) {
        g.menu_hotkey = names[idx].to_owned();
    }
    widgets::help(ui, "The key that opens and closes this menu. The default is F8. The new key works right away.");

    ui.checkbox("Show corner hint", &mut g.show_corner_hud);
    widgets::help(ui, "Shows a small note in a screen corner while the menu is closed, so you can see that the mod is loaded and which key opens the menu.");

    ui.disabled(!g.show_corner_hud, || {
        let mut c = Corner::ALL.iter().position(|c| *c == g.corner).unwrap_or(0);
        let labels: Vec<&str> = Corner::ALL.iter().map(|c| c.label()).collect();
        if ui.combo_simple_string("Corner", &mut c, &labels) {
            g.corner = Corner::ALL[c];
        }
        widgets::help(ui, "Which screen corner the hint uses.");
    });

    ui.slider_config("Text size", UI_SCALE_RANGE.0, UI_SCALE_RANGE.1)
        .display_format("%.2fx")
        .build(&mut g.ui_scale);
    widgets::help(ui, "Size of all overlay text. 1.00x is the default. Ctrl+click the slider to type a value.");

    ui.spacing();
    ui.separator();

    if ui.button("Save") {
        status = Some(match store.save() {
            Ok(()) => "Settings saved.".to_owned(),
            Err(e) => format!("Save failed: {e}"),
        });
    }
    widgets::help(ui, "Write the settings to the file now. Settings are also saved when you close the menu.");
    ui.same_line();
    if ui.button("Reload from file") {
        status = Some(match store.reload() {
            LoadOutcome::Loaded { notes } if notes.is_empty() => "Settings reloaded from the file.".to_owned(),
            LoadOutcome::Loaded { notes } => format!("Reloaded with corrections: {}", notes.join("; ")),
            LoadOutcome::CreatedDefault => "The file was missing, so a new one with defaults was created.".to_owned(),
            LoadOutcome::CreateFailed(e) | LoadOutcome::Unreadable(e) => format!("Reload failed: {e}"),
        });
    }
    widgets::help(ui, "Throw away unsaved changes and read the file again, for example after editing it by hand.");
    ui.same_line();
    if ui.button("Reset to defaults") {
        store.reset_to_defaults();
        status = Some("Defaults restored. Press Save, or close the menu, to keep them.".to_owned());
    }
    widgets::help(ui, "Set every option back to its default. Nothing is written until you save or close the menu.");

    if store.is_dirty() {
        ui.text_colored(WARN, "Unsaved changes");
    }

    ui.spacing();
    ui.separator();
    ui.text("Updates");
    ui.checkbox("Check for updates when the game starts", &mut store.current.updates.check_at_startup);
    widgets::help(
        ui,
        "When the game starts, dinput8.dll looks for a newer version of the mod in the project's GitHub repository and installs it before the mod loads. \
         It installs only files signed by the mod's author, never an older version, and keeps the previous version as er_seamless_qol.dll.bak. \
         Turning this off takes effect at the next game start.",
    );
    ui.text_disabled(format!("Installed version: {}", super::VERSION));
    ui.text_disabled(format!("Last check: {}", update_status.unwrap_or("no result (an older dinput8.dll, or the check has not run yet)")));

    ui.spacing();
    ui.separator();
    ui.text_disabled(format!("Settings file: {}", store.path().display()));
    ui.text_disabled(format!("Log file: {}", paths.log.display()));
    match &paths.dll {
        Some(dll) => ui.text_disabled(format!("Mod DLL: {}", dll.display())),
        None => ui.text_disabled("Mod DLL: path unknown"),
    }

    // Keep the hotkey name valid even if something above went wrong.
    if settings::parse_hotkey(&store.current.general.menu_hotkey).is_none() {
        store.current.general.menu_hotkey = settings::DEFAULT_HOTKEY.to_owned();
    }
    status
}

pub fn guide(ui: &Ui, query: &mut String, walkthrough: &mut Walkthrough) {
    widgets::seamless_only_warning(ui);
    ui.spacing();

    let replay_label = "Replay walkthrough";
    let button_w = ui.calc_text_size(replay_label)[0] + ui.clone_style().frame_padding[0] * 2.0;
    let spacing = ui.clone_style().item_spacing[0];
    ui.set_next_item_width((ui.content_region_avail()[0] - button_w - spacing).max(100.0));
    ui.input_text("##guide_search", query).hint("Search the guide...").build();
    ui.same_line();
    if ui.button(replay_label) {
        walkthrough.start();
    }

    let g = guide::bundled();
    let hits = g.search(query);
    let searching = !query.trim().is_empty();

    ui.child_window("##guide_body").build(|| {
        if hits.is_empty() {
            ui.text_disabled(format!("Nothing in the guide matches \"{}\".", query.trim()));
            return;
        }
        for i in hits {
            let s = &g.sections[i];
            if searching {
                // Show every match expanded while a search is active.
                ui.text_colored(widgets::ACCENT, &s.title);
                ui.separator();
                widgets::blocks(ui, &s.blocks);
                ui.spacing();
                ui.spacing();
            } else if ui.collapsing_header(format!("{}###guide_{i}", s.title), TreeNodeFlags::empty()) {
                ui.indent();
                widgets::blocks(ui, &s.blocks);
                ui.unindent();
                ui.spacing();
            }
        }
    });
}
