//! Teleport to a friend: the rules, kept free of game access so they can be
//! unit-tested.
//!
//! Near (up to `MAX_DISTANCE`, same area): the local character's physics
//! position is moved next to the friend.
//!
//! Far (anywhere else): the game's own grace warp takes you to the Site of
//! Grace nearest the friend (a loading screen), then the near move puts you
//! next to them. Every grace is a candidate: open world, Realm of Shadow,
//! legacy dungeons, the underground, catacombs and caves.
//!
//! Where the friend is comes from two sources:
//! - Physics: their physics position is in our frame while both of us are in
//!   the same area (verified in game: 3843 m shown, about 3.5 km real), so
//!   their position is ours plus the difference.
//! - The world map: the game keeps a map position for every remote player
//!   (`WorldMapRemotePlayerData`), converted from whatever map they are in.
//!
//! Physics is trusted only when the map agrees with it (some remote player on
//! the map within `MATCH_RADIUS` of where physics puts the friend). A friend
//! in another map (a dungeon while you are outside, say) gets no match: then
//! the map position is used, and the near move is refused because their
//! physics position is not in our frame.
//!
//! Map ids are `mAA_BB_CC_DD` packed as bytes `0xAABBCCDD`: AA is the area
//! (60 = Lands Between open world, 61 = Realm of Shadow), BB/CC the tile.

use std::time::{Duration, Instant};

use crate::game::worldmap::{WorldMap, grid_from_map, map_from_grid};
use crate::game::{Player, Snapshot, Vec3, chr_type};
use crate::graces::{GRACES, Grace};

pub const COOLDOWN: Duration = Duration::from_secs(5);
/// Farthest near move allowed (meters).
pub const MAX_DISTANCE: f32 = 350.0;
/// Land this far from the friend (meters), on the side you came from.
const SIDE_OFFSET: f32 = 1.2;
/// Start slightly above their feet so you do not clip into the ground.
const LIFT: f32 = 0.5;
/// Open-world areas: blocks `mAA_XX_ZZ_00` on one grid of 256 m tiles.
const OPEN_WORLD: [u8; 2] = [60, 61];
const LANDS_BETWEEN: u8 = 60;
const TILE: f32 = 256.0;
/// Larger than any open-world distance; beyond it the friend's position is a bad read.
const MAX_WORLD_DISTANCE: f32 = 20_000.0;
/// Moving this far (meters) within one map after a warp began counts as the
/// warp having landed. Walking this far during the load is not possible.
pub const WARP_MOVED: f32 = 30.0;
/// A remote player on the world map this close (map units = meters) to where
/// physics puts a friend is that friend.
pub const MATCH_RADIUS: f32 = 40.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocked {
    NotLoaded,
    YouAreDown,
    Hostile,
    TypesUnreadable,
    MapUnknown,
    TooFar(u32),
    /// The friend is in another map (dungeon, cave, underground...): no near move.
    OtherArea,
    Cooldown(u64),
    /// The friend's position could not be worked out.
    Unlocated,
    /// The friend is in another map and we are in the Realm of Shadow, where
    /// map positions cannot be turned into grace positions yet.
    RealmOfShadowMap,
    NoGrace,
}

/// `0x3C2A2400` -> `m60_42_36_00`.
pub fn map_name(id: u32) -> String {
    let [a, b, c, d] = id.to_be_bytes();
    format!("m{a:02}_{b:02}_{c:02}_{d:02}")
}

fn area(id: u32) -> u8 {
    id.to_be_bytes()[0]
}

fn is_open_world(id: u32) -> bool {
    OPEN_WORLD.contains(&area(id)) && id & 0xFF == 0
}

impl Blocked {
    pub fn reason(self) -> String {
        match self {
            Blocked::NotLoaded => "Your character is not loaded.".into(),
            Blocked::YouAreDown => "You are down.".into(),
            Blocked::Hostile => "An invader or other hostile player is in the session. Teleport is off until they leave.".into(),
            Blocked::TypesUnreadable => "Player types could not be read, so it cannot be checked that no invader is present.".into(),
            Blocked::MapUnknown => "The map area could not be read.".into(),
            Blocked::TooFar(m) => format!("They are {m} m away; a direct move works up to {} m.", MAX_DISTANCE as u32),
            Blocked::OtherArea => "They are in another area (a dungeon, cave or the underground, or outside of yours).".into(),
            Blocked::Cooldown(s) => format!("Wait {s} s."),
            Blocked::Unlocated => "Their position could not be worked out. Open the world map once, or ask them to move a little.".into(),
            Blocked::RealmOfShadowMap => {
                "In the Realm of Shadow, teleport works only while your friend is in the open world too (not in a dungeon).".into()
            },
            Blocked::NoGrace => "No Site of Grace found near them.".into(),
        }
    }
}

/// The checks shared by near and far teleport; returns the local player.
fn ready(snap: &Snapshot, last: Option<Instant>, now: Instant) -> Result<&Player, Blocked> {
    let local = snap.local.as_ref().ok_or(Blocked::NotLoaded)?;
    if local.is_down() {
        return Err(Blocked::YouAreDown);
    }
    for p in std::iter::once(local).chain(&snap.others) {
        match p.chr_type {
            Some(t) if chr_type::HOSTILE.contains(&t) => return Err(Blocked::Hostile),
            Some(t) if chr_type::is_known(t) => {},
            _ => return Err(Blocked::TypesUnreadable),
        }
    }
    if let Some(t) = last {
        let since = now.saturating_duration_since(t);
        if since < COOLDOWN {
            return Err(Blocked::Cooldown((COOLDOWN - since).as_secs_f32().ceil() as u64));
        }
    }
    Ok(local)
}

fn distance(a: Vec3, b: Vec3) -> f32 {
    a.iter().zip(b).map(|(a, b)| (a - b) * (a - b)).sum::<f32>().sqrt()
}

fn distance2(a: [f32; 2], b: [f32; 2]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

/// Map data good enough to tell areas apart: our map position and at least
/// one remote player.
fn usable_map(snap: &Snapshot) -> Option<(&WorldMap, [f32; 2])> {
    let map = snap.map.as_ref()?;
    let local = map.local?;
    (!map.remotes.is_empty()).then_some((map, local))
}

/// Where physics puts `friend` on the world map: our map position plus the
/// physics difference (map y grows to the south, world z to the north).
pub fn predicted_map(snap: &Snapshot, friend: &Player) -> Option<[f32; 2]> {
    let local = snap.local.as_ref()?;
    let here = snap.map.as_ref()?.local?;
    Some([here[0] + friend.position[0] - local.position[0], here[1] - (friend.position[2] - local.position[2])])
}

/// Whether a friend's physics position is in our frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frame {
    /// The world map agrees with physics.
    Same,
    /// The world map shows nobody where physics puts them: they are in
    /// another map, and their physics position means nothing here.
    Other,
    /// No map data to check against.
    Unknown,
}

pub fn frame_of(snap: &Snapshot, friend: &Player) -> Frame {
    let (Some((map, _)), Some(p)) = (usable_map(snap), predicted_map(snap, friend)) else { return Frame::Unknown };
    if map.remotes.iter().any(|&r| distance2(r, p) <= MATCH_RADIUS) { Frame::Same } else { Frame::Other }
}

/// Remote players on the map that no friend in our frame accounts for.
pub fn unclaimed_remotes(snap: &Snapshot) -> Vec<[f32; 2]> {
    let Some((map, _)) = usable_map(snap) else { return Vec::new() };
    let claimed: Vec<[f32; 2]> = snap.others.iter().filter_map(|f| predicted_map(snap, f)).collect();
    map.remotes.iter().copied().filter(|&r| !claimed.iter().any(|&c| distance2(r, c) <= MATCH_RADIUS)).collect()
}

/// Distance to a friend in meters. In another area their physics position is
/// a placeholder, so the world map positions are used (flat distance), or
/// `None` when the map cannot tell which entry is theirs.
pub fn friend_distance(snap: &Snapshot, friend: &Player) -> Option<f32> {
    let local = snap.local.as_ref()?;
    match frame_of(snap, friend) {
        Frame::Same | Frame::Unknown => Some(distance(friend.position, local.position)),
        Frame::Other => {
            let you = snap.map.as_ref()?.local?;
            friend_map_position(snap, friend).map(|f| distance2(f, you))
        },
    }
}

/// The friend's position on the world map, if it can be told.
pub fn friend_map_position(snap: &Snapshot, friend: &Player) -> Option<[f32; 2]> {
    match frame_of(snap, friend) {
        Frame::Same | Frame::Unknown => predicted_map(snap, friend),
        Frame::Other => {
            // Only unambiguous: one friend elsewhere, one unexplained map entry.
            let elsewhere = snap.others.iter().filter(|f| frame_of(snap, f) == Frame::Other).count();
            match unclaimed_remotes(snap)[..] {
                [only] if elsewhere == 1 => Some(only),
                _ => None,
            }
        },
    }
}

/// Whether the local player may move next to `target` right now (near teleport).
pub fn check(snap: &Snapshot, target: &Player, last: Option<Instant>, now: Instant) -> Result<(), Blocked> {
    let local = ready(snap, last, now)?;
    // Seamless Co-op leaves remote players' map id at 0xFFFFFFFF; ours must be readable.
    if !local.map_id.is_some_and(|m| (10..=99).contains(&area(m))) {
        return Err(Blocked::MapUnknown);
    }
    if frame_of(snap, target) == Frame::Other {
        return Err(Blocked::OtherArea);
    }
    let d = distance(target.position, local.position);
    if d > MAX_DISTANCE {
        return Err(Blocked::TooFar(d as u32));
    }
    Ok(())
}

/// Position of a block position on its region's open-world grid.
pub fn world_position(map: u32, block: Vec3) -> Option<Vec3> {
    let [a, x, z, d] = map.to_be_bytes();
    (OPEN_WORLD.contains(&a) && d == 0).then(|| [x as f32 * TILE + block[0], block[1], z as f32 * TILE + block[2]])
}

/// Which open-world region the local player's map belongs to.
fn region_of(map: u32) -> u8 {
    if is_open_world(map) {
        return area(map);
    }
    GRACES.iter().find(|g| g.map == map).map_or(LANDS_BETWEEN, |g| g.region)
}

/// How to reach a far friend: warp to `grace`, then move next to them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FarPlan {
    pub grace: Grace,
    /// From the grace to the friend (meters).
    pub grace_to_friend: f32,
}

fn nearest(candidates: impl Iterator<Item = (Grace, f32)>) -> Result<FarPlan, Blocked> {
    candidates
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(grace, grace_to_friend)| FarPlan { grace, grace_to_friend })
        .ok_or(Blocked::NoGrace)
}

/// Plan a far teleport to `target` (use when [`check`] says `TooFar` or `OtherArea`).
pub fn plan_far(snap: &Snapshot, target: &Player, last: Option<Instant>, now: Instant) -> Result<FarPlan, Blocked> {
    let local = ready(snap, last, now)?;
    let map = local.map_id.filter(|&m| (10..=99).contains(&area(m))).ok_or(Blocked::MapUnknown)?;
    let block = local.block_position.ok_or(Blocked::MapUnknown)?;
    let delta: Vec3 = std::array::from_fn(|i| target.position[i] - local.position[i]);
    let frame = frame_of(snap, target);

    // Same frame, both in the open world: physics, in 3D, open-world graces.
    if frame != Frame::Other
        && let Some(here) = world_position(map, block)
    {
        let friend: Vec3 = std::array::from_fn(|i| here[i] + delta[i]);
        if !friend.iter().all(|c| c.is_finite()) || distance(here, friend) > MAX_WORLD_DISTANCE {
            return Err(Blocked::MapUnknown);
        }
        let region = area(map);
        return nearest(
            GRACES.iter().filter(|g| area(g.map) == region && is_open_world(g.map)).map(|g| (*g, distance(g.world, friend))),
        );
    }
    // Same frame inside a dungeon: graces of this map, in its own coordinates.
    if frame == Frame::Same {
        let friend: Vec3 = std::array::from_fn(|i| block[i] + delta[i]);
        return nearest(GRACES.iter().filter(|g| g.map == map).filter_map(|g| Some((*g, distance(g.pos?, friend)))));
    }
    // Unknown frame inside a dungeon: no way to check physics.
    if frame == Frame::Unknown {
        return Err(Blocked::Unlocated);
    }
    // Another map: the world map position.
    let spot = friend_map_position(snap, target).ok_or(Blocked::Unlocated)?;
    if region_of(map) != LANDS_BETWEEN {
        return Err(Blocked::RealmOfShadowMap);
    }
    let grid = grid_from_map(spot);
    let we_are_outside = is_open_world(map);
    nearest(
        GRACES
            .iter()
            .filter(|g| g.region == LANDS_BETWEEN && g.map != map)
            // They are not in our frame, so not in the open world if we are.
            .filter(|g| !(we_are_outside && is_open_world(g.map)))
            .map(|g| (*g, distance2(map_from_grid(g.world[0], g.world[2]), map_from_grid(grid[0], grid[1])))),
    )
}

/// Where the local player was when a grace warp began.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WarpStart {
    pub map: Option<u32>,
    pub block: Option<Vec3>,
}

impl WarpStart {
    pub fn of(local: Option<&Player>) -> Self {
        Self { map: local.and_then(|l| l.map_id), block: local.and_then(|l| l.block_position) }
    }

    /// Whether `now` shows that the warp has happened (or is loading): the
    /// player is gone (loading screen), in another map, or far from the start.
    pub fn left(&self, now: Option<&Player>) -> bool {
        let Some(now) = now else { return true };
        if now.map_id != self.map {
            return true;
        }
        match (now.block_position, self.block) {
            (Some(a), Some(b)) => distance(a, b) > WARP_MOVED,
            _ => false,
        }
    }
}

/// Whether the local player is in the map of `grace`. Only meaningful once
/// [`WarpStart::left`] said the warp happened. The grace's own position is not
/// checked: the param position can be over 100 m from where the warp lands
/// (m60_41_54: 111 m, seen in game 2026-12-07).
pub fn at_grace(local: &Player, grace: &Grace) -> bool {
    local.map_id == Some(grace.map)
}

/// Landing spot: beside the friend, on the side the local player is on.
pub fn destination(from: Vec3, friend: Vec3) -> Vec3 {
    let (dx, dz) = (from[0] - friend[0], from[2] - friend[2]);
    let len = (dx * dx + dz * dz).sqrt();
    let (ux, uz) = if len > 0.01 { (dx / len, dz / len) } else { (1.0, 0.0) };
    [friend[0] + ux * SIDE_OFFSET, friend[1] + LIFT, friend[2] + uz * SIDE_OFFSET]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(id: usize, t: i32, map: u32, pos: Vec3, hp: i32) -> Player {
        Player { id, name: format!("p{id}"), position: pos, hp: Some((hp, 1000)), fp: None, chr_type: Some(t), map_id: Some(map), block_position: None }
    }

    fn snap(local: Player, others: Vec<Player>) -> Snapshot {
        Snapshot { local: Some(local), others, camera: None, map: None, problem: None }
    }

    fn with_map(mut s: Snapshot, local: [f32; 2], remotes: Vec<[f32; 2]>) -> Snapshot {
        s.map = Some(WorldMap { local: Some(local), remote_pages: vec![], remotes, zoom_step: None });
        s
    }

    const MAP: u32 = 0x3C2C_2400;

    #[test]
    fn friend_in_same_block_is_allowed() {
        let friend = player(2, chr_type::WHITE_PHANTOM, MAP, [10.0, 0.0, 0.0], 800);
        let s = snap(player(1, chr_type::LOCAL, MAP, [0.0; 3], 900), vec![friend.clone()]);
        assert_eq!(check(&s, &friend, None, Instant::now()), Ok(()));
    }

    #[test]
    fn any_hostile_player_blocks() {
        let friend = player(2, chr_type::WHITE_PHANTOM, MAP, [10.0, 0.0, 0.0], 800);
        let invader = player(3, chr_type::BLOODY_FINGER, MAP, [50.0, 0.0, 0.0], 800);
        let s = snap(player(1, chr_type::LOCAL, MAP, [0.0; 3], 900), vec![friend.clone(), invader]);
        assert_eq!(check(&s, &friend, None, Instant::now()), Err(Blocked::Hostile));
        // Also when the local player is the invader.
        let s = snap(player(1, chr_type::BLOODY_FINGER, MAP, [0.0; 3], 900), vec![friend.clone()]);
        assert_eq!(check(&s, &friend, None, Instant::now()), Err(Blocked::Hostile));
    }

    #[test]
    fn unreadable_types_block() {
        let friend = player(2, 12345, MAP, [10.0, 0.0, 0.0], 800);
        let s = snap(player(1, chr_type::LOCAL, MAP, [0.0; 3], 900), vec![friend.clone()]);
        assert_eq!(check(&s, &friend, None, Instant::now()), Err(Blocked::TypesUnreadable));
    }

    #[test]
    fn too_far_and_unreadable_maps_block() {
        let friend = player(2, chr_type::WHITE_PHANTOM, MAP, [MAX_DISTANCE + 10.0, 0.0, 0.0], 800);
        let s = snap(player(1, chr_type::LOCAL, MAP, [0.0; 3], 900), vec![friend.clone()]);
        assert_eq!(check(&s, &friend, None, Instant::now()), Err(Blocked::TooFar(MAX_DISTANCE as u32 + 10)));
        let friend = player(2, chr_type::WHITE_PHANTOM, MAP, [10.0, 0.0, 0.0], 800);
        let s = snap(player(1, chr_type::LOCAL, 0xFFFF_FFFF, [0.0; 3], 900), vec![friend.clone()]);
        assert_eq!(check(&s, &friend, None, Instant::now()), Err(Blocked::MapUnknown));
    }

    #[test]
    fn seamless_remote_without_map_id_uses_distance() {
        // What Seamless Co-op gives for a remote player: type 0, map id 0xFFFFFFFF.
        let near = player(2, chr_type::LOCAL, 0xFFFF_FFFF, [10.0, 0.0, 0.0], 800);
        let s = snap(player(1, chr_type::LOCAL, MAP, [0.0; 3], 900), vec![near.clone()]);
        assert_eq!(check(&s, &near, None, Instant::now()), Ok(()));
        let far = player(2, chr_type::LOCAL, 0xFFFF_FFFF, [3843.0, 0.0, 0.0], 800);
        let s = snap(player(1, chr_type::LOCAL, MAP, [0.0; 3], 900), vec![far.clone()]);
        assert_eq!(check(&s, &far, None, Instant::now()), Err(Blocked::TooFar(3843)));
    }

    #[test]
    fn map_decides_the_frame() {
        // Physics puts the friend 10 m east and 20 m north: map (+10, -20).
        let friend = player(2, chr_type::LOCAL, 0xFFFF_FFFF, [10.0, 0.0, 20.0], 800);
        let base = snap(player(1, chr_type::LOCAL, MAP, [0.0; 3], 900), vec![friend.clone()]);
        let s = with_map(base.clone(), [1000.0, 1000.0], vec![[1010.0, 980.0]]);
        assert_eq!(frame_of(&s, &friend), Frame::Same);
        assert_eq!(check(&s, &friend, None, Instant::now()), Ok(()));
        // The map shows them 2 km away: their physics is not in our frame.
        let s = with_map(base.clone(), [1000.0, 1000.0], vec![[3000.0, 1000.0]]);
        assert_eq!(frame_of(&s, &friend), Frame::Other);
        assert_eq!(check(&s, &friend, None, Instant::now()), Err(Blocked::OtherArea));
        assert_eq!(friend_map_position(&s, &friend), Some([3000.0, 1000.0]));
        // No remote players on the map: fall back to physics.
        let s = with_map(base, [1000.0, 1000.0], vec![]);
        assert_eq!(frame_of(&s, &friend), Frame::Unknown);
        assert_eq!(check(&s, &friend, None, Instant::now()), Ok(()));
    }

    #[test]
    fn ambiguous_map_entries_are_not_guessed() {
        let a = player(2, chr_type::LOCAL, 0xFFFF_FFFF, [10.0, 0.0, 0.0], 800);
        let b = player(3, chr_type::LOCAL, 0xFFFF_FFFF, [-10.0, 0.0, 0.0], 800);
        let s = snap(player(1, chr_type::LOCAL, MAP, [0.0; 3], 900), vec![a.clone(), b]);
        let s = with_map(s, [1000.0, 1000.0], vec![[3000.0, 1000.0], [5000.0, 1000.0]]);
        assert_eq!(friend_map_position(&s, &a), None);
        assert_eq!(unclaimed_remotes(&s).len(), 2);
    }

    #[test]
    fn map_names_use_the_game_notation() {
        assert_eq!(map_name(0x3C2A_2400), "m60_42_36_00");
        assert_eq!(map_name(0x0A00_0000), "m10_00_00_00");
    }

    #[test]
    fn being_down_blocks() {
        let friend = player(2, chr_type::WHITE_PHANTOM, MAP, [10.0, 0.0, 0.0], 800);
        let s = snap(player(1, chr_type::LOCAL, MAP, [0.0; 3], 0), vec![friend.clone()]);
        assert_eq!(check(&s, &friend, None, Instant::now()), Err(Blocked::YouAreDown));
    }

    #[test]
    fn cooldown_counts_down() {
        let friend = player(2, chr_type::WHITE_PHANTOM, MAP, [10.0, 0.0, 0.0], 800);
        let s = snap(player(1, chr_type::LOCAL, MAP, [0.0; 3], 900), vec![friend.clone()]);
        let t = Instant::now();
        assert_eq!(check(&s, &friend, Some(t), t + Duration::from_secs(2)), Err(Blocked::Cooldown(3)));
        assert_eq!(check(&s, &friend, Some(t), t + COOLDOWN), Ok(()));
    }

    #[test]
    fn destination_is_beside_the_friend_on_our_side() {
        let d = destination([0.0, 0.0, 0.0], [10.0, 5.0, 0.0]);
        assert!((d[0] - (10.0 - SIDE_OFFSET)).abs() < 1e-4 && (d[1] - 5.5).abs() < 1e-4 && d[2].abs() < 1e-4, "{d:?}");
        let d = destination([3.0, 0.0, 3.0], [3.0, 0.0, 3.0]);
        assert!(((d[0] - 3.0).powi(2) + (d[2] - 3.0).powi(2)).sqrt() - SIDE_OFFSET < 1e-4);
    }

    #[test]
    fn world_position_uses_the_tile_grid() {
        let w = world_position(0x3C2C_2300, [-38.24, 74.57, 47.26]).unwrap();
        assert!((w[0] - (44.0 * 256.0 - 38.24)).abs() < 1e-3 && (w[2] - (35.0 * 256.0 + 47.26)).abs() < 1e-3, "{w:?}");
        assert_eq!(world_position(0x0A00_0000, [0.0; 3]), None, "legacy dungeon");
    }

    #[test]
    fn far_plan_picks_the_grace_nearest_the_friend() {
        // You at grace 61443500 (m60_44_35); the friend stands at grace
        // 61453600 (m60_45_36, block (119.59, 20.84, -43.99)), about 430 m away.
        let mut you = player(1, chr_type::LOCAL, 0x3C2C_2300, [0.0; 3], 900);
        you.block_position = Some([-38.24, 74.57, 47.26]);
        let here = world_position(0x3C2C_2300, [-38.24, 74.57, 47.26]).unwrap();
        let there = world_position(0x3C2D_2400, [119.59, 20.84, -43.99]).unwrap();
        let rel: Vec3 = std::array::from_fn(|i| there[i] - here[i]);
        let friend = player(2, chr_type::LOCAL, 0xFFFF_FFFF, rel, 800);
        let s = snap(you, vec![friend.clone()]);
        assert!(matches!(check(&s, &friend, None, Instant::now()), Err(Blocked::TooFar(_))));
        let plan = plan_far(&s, &friend, None, Instant::now()).unwrap();
        assert_eq!(plan.grace.row, 61453600);
        assert!(plan.grace_to_friend < 1.0, "{plan:?}");
    }

    #[test]
    fn friend_in_a_dungeon_gets_a_dungeon_grace() {
        // We stand in the open world at m60_42_36; the map shows the friend at
        // the Stormveil grace 100000 (m10_00), which is not in our frame.
        let mut you = player(1, chr_type::LOCAL, 0x3C2A_2400, [0.0; 3], 900);
        you.block_position = Some([0.0; 3]);
        let here_grid = world_position(0x3C2A_2400, [0.0; 3]).unwrap();
        let stormveil = GRACES.iter().find(|g| g.row == 100000).unwrap();
        let friend = player(2, chr_type::LOCAL, 0xFFFF_FFFF, [5.0, 0.0, 5.0], 800); // garbage physics
        let s = snap(you, vec![friend.clone()]);
        let s = with_map(s, map_from_grid(here_grid[0], here_grid[2]), vec![map_from_grid(stormveil.world[0], stormveil.world[2])]);
        assert_eq!(check(&s, &friend, None, Instant::now()), Err(Blocked::OtherArea));
        let plan = plan_far(&s, &friend, None, Instant::now()).unwrap();
        assert_eq!(area(plan.grace.map), 10, "{plan:?}");
        assert!(plan.grace_to_friend < 1.0, "{plan:?}");
    }

    #[test]
    fn far_plan_from_inside_a_dungeon_to_the_open_world() {
        // We are in Stormveil (m10_00); the friend is out at grace 61423600 (m60_42_36).
        let stormveil = GRACES.iter().find(|g| g.row == 100000).unwrap();
        let target = GRACES.iter().find(|g| g.row == 61423600).unwrap();
        let mut you = player(1, chr_type::LOCAL, stormveil.map, [0.0; 3], 900);
        you.block_position = stormveil.pos;
        let friend = player(2, chr_type::LOCAL, 0xFFFF_FFFF, [1.0, 0.0, 1.0], 800);
        let s = snap(you, vec![friend.clone()]);
        let s = with_map(s, map_from_grid(stormveil.world[0], stormveil.world[2]), vec![map_from_grid(target.world[0], target.world[2])]);
        let plan = plan_far(&s, &friend, None, Instant::now()).unwrap();
        assert_eq!(plan.grace.row, 61423600, "{plan:?}");
    }

    #[test]
    fn far_plan_inside_the_same_dungeon_uses_its_graces() {
        let g0 = GRACES.iter().find(|g| g.row == 100000).unwrap();
        let g5 = GRACES.iter().find(|g| g.row == 100005).unwrap();
        let mut you = player(1, chr_type::LOCAL, g0.map, [0.0; 3], 900);
        you.block_position = g0.pos;
        let rel: Vec3 = std::array::from_fn(|i| g5.pos.unwrap()[i] - g0.pos.unwrap()[i]);
        let friend = player(2, chr_type::LOCAL, 0xFFFF_FFFF, rel, 800);
        let s = snap(you, vec![friend.clone()]);
        let p = predicted_map(&with_map(s.clone(), [3000.0, 6000.0], vec![]), &friend).unwrap();
        let s = with_map(s, [3000.0, 6000.0], vec![p]);
        let plan = plan_far(&s, &friend, None, Instant::now()).unwrap();
        assert_eq!(plan.grace.row, 100005, "{plan:?}");
    }

    #[test]
    fn distance_to_a_friend_in_another_area_uses_the_map() {
        // Seen in game 2026-12-07: us in the Roundtable Hold, the friend outside.
        // Their physics position is a placeholder (block origin of our map).
        let friend = player(2, chr_type::WHITE_PHANTOM, MAP, [328.0, 16.0, 304.0], 800);
        let s = snap(player(1, chr_type::LOCAL, 0x0B0A_0000, [-2.86, -5.96, -1.82], 900), vec![friend.clone()]);
        let s = with_map(s, [2833.0, 7608.0], vec![[3727.0, 2717.0]]);
        assert_eq!(frame_of(&s, &friend), Frame::Other);
        let d = friend_distance(&s, &friend).unwrap();
        assert!((d - 4972.0).abs() < 1.0, "{d}");
        // Same area: the 3D distance.
        let near = player(2, chr_type::WHITE_PHANTOM, MAP, [3.0, 0.0, 4.0], 800);
        let s = snap(player(1, chr_type::LOCAL, MAP, [0.0; 3], 900), vec![near.clone()]);
        assert_eq!(friend_distance(&s, &near), Some(5.0));
    }

    #[test]
    fn arrival_at_grace() {
        let g = GRACES.iter().find(|g| g.row == 63415400).unwrap();
        // Real warp, 2026-12-07: from the Roundtable Hold to m60_41_54, landing
        // at (-25.26, 847.67, 63.13), 111 m from the param position.
        let mut before = player(1, chr_type::LOCAL, 0x0B0A_0000, [0.0; 3], 900);
        before.block_position = Some([-330.86, -21.96, -305.82]);
        let start = WarpStart::of(Some(&before));
        assert!(!start.left(Some(&before)), "nothing happened yet");
        assert!(start.left(None), "loading screen");
        let mut after = player(1, chr_type::LOCAL, g.map, [0.0; 3], 900);
        after.block_position = Some([-25.26, 847.67, 63.13]);
        assert!(start.left(Some(&after)));
        assert!(at_grace(&after, g));
        // Warping inside one map: a few steps are not a warp, a long jump is.
        let mut walked = before.clone();
        walked.block_position = Some([-320.0, -21.96, -300.0]);
        assert!(!start.left(Some(&walked)));
        walked.block_position = Some([-200.0, -21.96, -300.0]);
        assert!(start.left(Some(&walked)));
        assert!(!at_grace(&before, g));
    }

    #[test]
    fn grace_table_covers_every_region() {
        assert!(GRACES.len() > 400);
        for a in [10, 11, 12, 13, 15, 16, 30, 31, 32, 34, 35, 39, 60, 61] {
            assert!(GRACES.iter().any(|g| area(g.map) == a), "no grace in m{a}");
        }
        assert!(GRACES.iter().all(|g| OPEN_WORLD.contains(&g.region)));
    }
}
