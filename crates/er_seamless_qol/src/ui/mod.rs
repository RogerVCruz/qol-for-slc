//! The overlay: hotkey, menu window, corner hint and walkthrough.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use hudhook::imgui::{Condition, Context, FontConfig, FontSource, Io, Key, Ui};
use hudhook::{ImguiRenderLoop, MessageFilter, RenderContext};
use tracing::{error, info, warn};

use crate::game;
use crate::guide;
use crate::input_block;
use crate::paths::Paths;
use crate::settings::{self, Corner, SettingsStore};

mod indicators;
mod map_markers;
mod party_hud;
mod tabs;
mod walkthrough;
mod widgets;

use walkthrough::{Outcome, Walkthrough};

pub const MOD_NAME: &str = "Seamless Co-op QoL";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The font atlas is rasterized large and scaled down, so text stays sharp
/// at every Text size setting (downscaling looks fine, upscaling blurs).
const FONT_ATLAS_PX: f32 = 32.0;
/// Text height at Text size 1.00x.
const BASE_FONT_PX: f32 = 16.0;
const STATUS_TIME: Duration = Duration::from_secs(4);
/// Far teleport: wait at least this long after the warp before checking
/// arrival (the loading screen has not started yet right after the call).
const HOP_MIN_WAIT: Duration = Duration::from_secs(4);
/// Stand at the grace this long before the final move, so the area and the
/// friend's position are loaded.
const HOP_SETTLE: Duration = Duration::from_secs(2);
const HOP_TIMEOUT: Duration = Duration::from_secs(90);

/// A far teleport between the grace warp and the final move.
#[derive(Debug, Clone)]
struct PendingHop {
    /// Friend's character name (their `PlayerIns` may be recreated by the load).
    friend: String,
    grace: crate::graces::Grace,
    started: Instant,
    arrived: Option<Instant>,
    /// Where we were when the warp began, and whether we have left it since.
    from: crate::teleport::WarpStart,
    left: bool,
}

pub struct Overlay {
    store: SettingsStore,
    paths: Paths,
    menu_open: bool,
    walkthrough: Walkthrough,
    guide_query: String,
    status: Option<(String, Instant)>,
    /// Read by `message_filter(&self)`, which runs on the window-procedure side.
    capture_input: AtomicBool,
    /// Set if our UI code panicked; the overlay then stays hidden.
    disabled: bool,
    tracker: game::Tracker,
    snapshot: game::Snapshot,
    calibration: indicators::Calibration,
    /// Player waiting for "Teleport to X?" confirmation.
    teleport_pending: Option<usize>,
    last_teleport: Option<Instant>,
    /// Far teleport in progress: warped to a grace, waiting to arrive.
    hop: Option<PendingHop>,
    /// Result of the loader's update check, read once at startup.
    update_status: Option<String>,
    started: Instant,
    /// The world map's view in the last frame, while the map is open.
    map_view: Option<game::worldmap::MapView>,
    /// Remote players on the world map at the last log line (count, pages).
    logged_remotes: Option<Vec<(i32, bool)>>,
    logged_view_open: bool,
}

impl Overlay {
    pub fn new(paths: Paths, store: SettingsStore) -> Self {
        let update_status = std::fs::read_to_string(&paths.update_status).ok().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
        if let Some(s) = &update_status {
            info!("update status from the loader: {s}");
        }
        Self {
            store,
            paths,
            menu_open: false,
            walkthrough: Walkthrough::default(),
            guide_query: String::new(),
            status: None,
            capture_input: AtomicBool::new(false),
            disabled: false,
            tracker: game::Tracker::default(),
            snapshot: game::Snapshot::default(),
            calibration: indicators::Calibration::default(),
            teleport_pending: None,
            last_teleport: None,
            hop: None,
            update_status,
            started: Instant::now(),
            map_view: None,
            logged_remotes: None,
            logged_view_open: false,
        }
    }

    fn do_teleport(&mut self, id: usize) {
        use crate::teleport::{Blocked, check, plan_far};
        self.teleport_pending = None;
        if self.hop.is_some() {
            self.set_status("A teleport is already in progress.");
            return;
        }
        let Some(target) = self.snapshot.others.iter().find(|p| p.id == id).cloned() else {
            self.set_status("That player is no longer loaded.");
            return;
        };
        let now = Instant::now();
        match check(&self.snapshot, &target, self.last_teleport, now) {
            Ok(()) => self.move_next_to(&target, now),
            Err(far @ (Blocked::TooFar(_) | Blocked::OtherArea)) => match plan_far(&self.snapshot, &target, self.last_teleport, now) {
                Ok(plan) => {
                    let how = match far {
                        Blocked::TooFar(m) => format!("{m} m away"),
                        _ => "in another area".to_owned(),
                    };
                    self.start_far(&target, plan, &how, now);
                },
                Err(why) => {
                    info!("teleport to {}: far teleport refused: {}", target.name, why.reason());
                    self.set_status(why.reason());
                },
            },
            Err(why) => {
                info!("teleport to {}: refused: {}", target.name, why.reason());
                self.set_status(why.reason());
            },
        }
    }

    /// Near teleport: move our physics position next to `target`.
    fn move_next_to(&mut self, target: &game::Player, now: Instant) {
        let Some(from) = self.snapshot.local.as_ref().map(|l| l.position) else { return };
        let dest = crate::teleport::destination(from, target.position);
        let meters = indicators::distance(from, target.position);
        match self.tracker.teleport_local_to(dest) {
            Ok(()) => {
                self.last_teleport = Some(now);
                info!("teleport: moved {meters:.0} m to {}", target.name);
                self.set_status(format!("Teleported to {}.", target.name));
                self.set_menu_open(false);
            },
            Err(e) => {
                warn!("teleport to {} failed: {e}", target.name);
                self.set_status(format!("Teleport failed: {e}"));
            },
        }
    }

    /// Far teleport, step 1: the game's grace warp to the grace nearest `target`.
    fn start_far(&mut self, target: &game::Player, plan: crate::teleport::FarPlan, how: &str, now: Instant) {
        let g = plan.grace;
        info!(
            "teleport to {}: {how}, warping to grace {} (entity {}, {}), {:.0} m from them",
            target.name,
            g.row,
            g.entity,
            crate::teleport::map_name(g.map),
            plan.grace_to_friend
        );
        match self.tracker.warp_to_grace(g.entity) {
            Ok(()) => {
                self.last_teleport = Some(now);
                let from = crate::teleport::WarpStart::of(self.snapshot.local.as_ref());
                self.hop = Some(PendingHop { friend: target.name.clone(), grace: g, started: now, arrived: None, from, left: false });
                self.set_status(format!("Warping to the Site of Grace nearest {}...", target.name));
                self.set_menu_open(false);
            },
            Err(e) => {
                warn!("teleport to {}: grace warp failed: {e}", target.name);
                self.set_status(format!("Teleport failed: {e}"));
            },
        }
    }

    /// Far teleport, step 2: once we stand at the grace, move next to the friend.
    fn update_hop(&mut self) {
        let Some(hop) = self.hop.as_mut() else { return };
        let now = Instant::now();
        let elapsed = now.duration_since(hop.started);
        if elapsed > HOP_TIMEOUT {
            warn!("teleport to {}: did not arrive at grace {} within {} s", hop.friend, hop.grace.row, HOP_TIMEOUT.as_secs());
            self.hop = None;
            self.set_status("Teleport: the warp did not arrive at the Site of Grace.");
            return;
        }
        hop.left |= hop.from.left(self.snapshot.local.as_ref());
        let here = hop.left && self.snapshot.local.as_ref().is_some_and(|l| crate::teleport::at_grace(l, &hop.grace));
        if elapsed < HOP_MIN_WAIT || !here {
            hop.arrived = None;
            return;
        }
        let arrived = *hop.arrived.get_or_insert(now);
        if now.duration_since(arrived) < HOP_SETTLE {
            return;
        }
        let hop = self.hop.take().expect("checked above");
        info!("teleport to {}: arrived at grace {} after {:.1} s", hop.friend, hop.grace.row, elapsed.as_secs_f32());
        let Some(target) = self.snapshot.others.iter().find(|p| p.name == hop.friend).cloned() else {
            self.set_status(format!("At the Site of Grace; {} is no longer in the session.", hop.friend));
            return;
        };
        // The cooldown counts from the warp; the final move belongs to it.
        match crate::teleport::check(&self.snapshot, &target, None, now) {
            Ok(()) => self.move_next_to(&target, now),
            Err(why) => {
                info!("teleport to {}: final move refused: {}", target.name, why.reason());
                self.set_status(format!("At the Site of Grace nearest {}. {}", target.name, why.reason()));
            },
        }
    }

    /// Log when the set of remote players on the world map changes, with
    /// what the mod makes of each friend: a record for checking in game.
    fn log_map_changes(&mut self) {
        let Some(map) = self.snapshot.map.as_ref() else { return };
        if self.logged_remotes.as_ref() == Some(&map.remote_pages) {
            return;
        }
        self.logged_remotes = Some(map.remote_pages.clone());
        let fmt = |p: [f32; 2]| format!("({:.0}, {:.0})", p[0], p[1]);
        let remotes: Vec<String> = map.remotes.iter().zip(&map.remote_pages).map(|(p, (page, shown))| format!("{} page {page}{}", fmt(*p), if *shown { " shown" } else { "" })).collect();
        info!("world map: you at {}, remote players: [{}]", map.local.map_or("?".to_owned(), fmt), remotes.join(", "));
        for f in &self.snapshot.others {
            info!(
                "world map:   {}: {:?}, physics puts them at {}",
                f.name,
                crate::teleport::frame_of(&self.snapshot, f),
                crate::teleport::predicted_map(&self.snapshot, f).map_or("?".to_owned(), fmt)
            );
        }
    }

    fn hotkey(&self) -> Key {
        settings::parse_hotkey(&self.store.current.general.menu_hotkey).unwrap_or(Key::F8)
    }

    fn set_status(&mut self, msg: impl Into<String>) {
        self.status = Some((msg.into(), Instant::now()));
    }

    fn autosave(&mut self, reason: &str) {
        match self.store.autosave() {
            Ok(true) => info!("settings saved ({reason})"),
            Ok(false) => {},
            Err(e) => {
                warn!("settings save failed ({reason}): {e}");
                self.set_status(format!("Save failed: {e}"));
            },
        }
    }

    fn set_menu_open(&mut self, open: bool) {
        if open == self.menu_open {
            return;
        }
        self.menu_open = open;
        let s = input_block::stats();
        info!(
            "menu {}; DirectInput calls so far: state={} data={} withheld={}; cursor moves dropped={}",
            if open { "opened" } else { "closed" },
            s.state_calls,
            s.data_calls,
            s.blocked,
            crate::cursor_free::dropped_moves()
        );
        if open {
            if !self.store.current.general.first_run_done && !self.walkthrough.open {
                self.walkthrough.start();
            }
        } else {
            // Closing the menu also closes the walkthrough without marking it
            // done, so it comes back on the next open.
            self.walkthrough.open = false;
            self.autosave("menu closed");
        }
    }

    fn frame(&mut self, ui: &Ui) {
        if ui.is_key_pressed_no_repeat(self.hotkey()) {
            self.set_menu_open(!self.menu_open);
        }

        // Read game state when a feature needs it, or for the menu.
        let cfg = &self.store.current;
        if cfg.indicators.enabled || cfg.party_hud.enabled || cfg.world_map.enabled || self.menu_open || self.hop.is_some() {
            self.snapshot = self.tracker.snapshot();
        }
        self.update_hop();
        self.log_map_changes();
        let cfg = &self.store.current;
        let map_view = if cfg.world_map.enabled { game::resolved().and_then(|r| game::worldmap::view(r, ui.io().display_size)) } else { None };
        self.map_view = map_view;
        if map_view.is_some() != self.logged_view_open {
            self.logged_view_open = map_view.is_some();
            match map_view {
                Some(v) => info!("world map open: center ({:.0}, {:.0}), {:.3} px per m", v.center[0], v.center[1], v.px_per_unit),
                None => info!("world map closed"),
            }
        }
        match map_view {
            // The world map is open: highlight friends on it, and hide the 3D markers.
            Some(view) => {
                let t = self.started.elapsed().as_secs_f32();
                map_markers::draw(ui, &self.snapshot, &cfg.world_map, &cfg.indicators, &view, self.calibration.mark_self_on_map, t);
            },
            None => indicators::draw(ui, &self.snapshot, &cfg.indicators, self.calibration),
        }
        let hint_shares_corner = cfg.general.show_corner_hud && !self.menu_open && cfg.general.corner == cfg.party_hud.corner;
        party_hud::draw(ui, &self.snapshot, &cfg.party_hud, &cfg.indicators, hint_shares_corner);

        if self.store.current.general.show_corner_hud && !self.menu_open {
            self.corner_hint(ui);
        }
        if self.menu_open {
            self.menu(ui);
        }
        if self.walkthrough.open {
            match self.walkthrough.draw(ui, guide::bundled().walkthrough()) {
                Outcome::Running => {},
                done @ (Outcome::Finished | Outcome::Skipped) => {
                    info!("walkthrough {done:?}");
                    self.store.current.general.first_run_done = true;
                    self.autosave("walkthrough closed");
                },
            }
        }

        let captured = self.menu_open || self.walkthrough.open;
        self.capture_input.store(captured, Ordering::Relaxed);
        input_block::set_captured(captured);
        crate::cursor_free::set_freed(captured);
    }

    fn corner_hint(&self, ui: &Ui) {
        let g = &self.store.current.general;
        let [w, h] = ui.io().display_size;
        let m = 12.0;
        let (pos, pivot) = match g.corner {
            Corner::TopLeft => ([m, m], [0.0, 0.0]),
            Corner::TopRight => ([w - m, m], [1.0, 0.0]),
            Corner::BottomLeft => ([m, h - m], [0.0, 1.0]),
            Corner::BottomRight => ([w - m, h - m], [1.0, 1.0]),
        };
        ui.window("##er_qol_corner_hint")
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
                ui.text(format!("{MOD_NAME} v{VERSION} loaded"));
                ui.text_disabled(format!("{}: open menu", g.menu_hotkey));
                if !g.first_run_done {
                    ui.text_disabled("First time? Open the menu for a short guide.");
                }
                if let Some(s) = self.update_status.as_deref()
                    && s.starts_with("Updated")
                    && self.started.elapsed() < Duration::from_secs(60)
                {
                    ui.text_colored(widgets::ACCENT, s);
                }
            });
    }

    fn menu(&mut self, ui: &Ui) {
        let [w, h] = ui.io().display_size;
        let font = ui.current_font_size();
        let mut keep_open = true;
        let mut teleport_action = tabs::TeleportAction::None;
        ui.window(format!("{MOD_NAME}  v{VERSION}###er_qol_menu"))
            .opened(&mut keep_open)
            .position([w * 0.5, h * 0.5], Condition::FirstUseEver)
            .position_pivot([0.5, 0.5])
            .size([font * 38.0, font * 30.0], Condition::FirstUseEver)
            .collapsible(false)
            .build(|| {
                if let Some(_bar) = ui.tab_bar("##er_qol_tabs") {
                    if let Some(_tab) = ui.tab_item("Party") {
                        let cfg = &mut self.store.current;
                        tabs::party(ui, &mut cfg.party_hud, &self.snapshot, &cfg.indicators);
                    }
                    if let Some(_tab) = ui.tab_item("Teleport") {
                        let cfg = &mut self.store.current;
                        let busy = self.hop.as_ref().map(|h| h.friend.as_str());
                        teleport_action =
                            tabs::teleport(ui, &self.snapshot, &mut cfg.teleport, &cfg.indicators, self.teleport_pending, self.last_teleport, busy);
                    }
                    if let Some(_tab) = ui.tab_item("Indicators") {
                        let cfg = &mut self.store.current;
                        tabs::indicators(ui, &mut cfg.indicators, &mut cfg.world_map, &self.snapshot, &self.tracker.discovered, &mut self.calibration, self.map_view);
                    }
                    if let Some(_tab) = ui.tab_item("Settings")
                        && let Some(msg) = tabs::settings(ui, &mut self.store, &self.paths, self.update_status.as_deref())
                    {
                        self.status = Some((msg, Instant::now()));
                    }
                    if let Some(_tab) = ui.tab_item("Guide") {
                        tabs::guide(ui, &mut self.guide_query, &mut self.walkthrough);
                    }
                }
                if let Some((msg, at)) = &self.status
                    && at.elapsed() < STATUS_TIME
                {
                    ui.separator();
                    ui.text_wrapped(msg);
                }
            });
        match teleport_action {
            tabs::TeleportAction::None => {},
            tabs::TeleportAction::Ask(id) => self.teleport_pending = Some(id),
            tabs::TeleportAction::Cancel => self.teleport_pending = None,
            tabs::TeleportAction::Go(id) => self.do_teleport(id),
        }
        if !keep_open {
            self.set_menu_open(false);
        }
    }
}

impl ImguiRenderLoop for Overlay {
    fn initialize<'a>(&'a mut self, ctx: &mut Context, _render_context: &'a mut dyn RenderContext) {
        ctx.fonts().add_font(&[FontSource::DefaultFontData {
            config: Some(FontConfig { size_pixels: FONT_ATLAS_PX, ..FontConfig::default() }),
        }]);
        let style = ctx.style_mut();
        style.window_rounding = 6.0;
        style.frame_rounding = 4.0;
        info!("overlay initialized: the game's first DX12 frame reached the hook");
    }

    fn before_render<'a>(&'a mut self, ctx: &mut Context, _render_context: &'a mut dyn RenderContext) {
        let interactive = !self.disabled && (self.menu_open || self.walkthrough.open);
        let io = ctx.io_mut();
        io.mouse_draw_cursor = interactive;
        io.font_global_scale = self.store.current.general.ui_scale * BASE_FONT_PX / FONT_ATLAS_PX;
    }

    fn render(&mut self, ui: &mut Ui) {
        if self.disabled {
            return;
        }
        if let Err(payload) = catch_unwind(AssertUnwindSafe(|| self.frame(ui))) {
            let msg = payload
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown panic".to_owned());
            error!("overlay UI panicked and is now disabled for this session: {msg}");
            self.disabled = true;
            self.menu_open = false;
            self.walkthrough.open = false;
            self.capture_input.store(false, Ordering::Relaxed);
            input_block::set_captured(false);
            crate::cursor_free::set_freed(false);
        }
    }

    fn message_filter(&self, _io: &Io) -> MessageFilter {
        if self.capture_input.load(Ordering::Relaxed) { MessageFilter::InputAll } else { MessageFilter::empty() }
    }
}
