//! Teleport to a friend: the rules, kept free of game access so they can be
//! unit-tested.
//!
//! Near (up to `MAX_DISTANCE`): the local character's physics position is
//! moved next to the friend. Both are in the same loaded physics world.
//!
//! Far (open world only): the game's own grace warp takes you to the Site of
//! Grace nearest the friend (a loading screen), then the near move puts you
//! next to them. The friend's world position is ours plus the difference of
//! the two physics positions, which share one frame (verified in game).
//!
//! Map ids are `mAA_BB_CC_DD` packed as bytes `0xAABBCCDD`: AA is the region
//! (60 = open world), BB/CC the tile. Requiring the whole id to match (the
//! first version) refused friends on a neighbouring open-world tile.

use std::time::{Duration, Instant};

use crate::game::{Player, Snapshot, Vec3, chr_type};
use crate::graces::{GRACES, Grace};

pub const COOLDOWN: Duration = Duration::from_secs(5);
/// Farthest teleport allowed (meters).
pub const MAX_DISTANCE: f32 = 350.0;
/// Land this far from the friend (meters), on the side you came from.
const SIDE_OFFSET: f32 = 1.2;
/// Start slightly above their feet so you do not clip into the ground.
const LIFT: f32 = 0.5;
/// Open-world areas: blocks `mAA_XX_ZZ_00` on one grid of 256 m tiles.
const OPEN_WORLD: [u8; 2] = [60, 61];
const TILE: f32 = 256.0;
/// Larger than any open-world distance; beyond it the friend's position is a bad read.
const MAX_WORLD_DISTANCE: f32 = 20_000.0;
/// After a warp, this close to the grace (meters) counts as arrived.
pub const ARRIVAL_RADIUS: f32 = 30.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocked {
    NotLoaded,
    YouAreDown,
    Hostile,
    TypesUnreadable,
    MapUnknown,
    OtherRegion { you: u32, them: u32 },
    TooFar(u32),
    Cooldown(u64),
    /// Far teleport needs you in the open world.
    NotOpenWorld,
    NoGrace,
}

/// `0x3C2A2400` -> `m60_42_36_00`.
pub fn map_name(id: u32) -> String {
    let [a, b, c, d] = id.to_be_bytes();
    format!("m{a:02}_{b:02}_{c:02}_{d:02}")
}

fn region(id: u32) -> u8 {
    id.to_be_bytes()[0]
}

impl Blocked {
    pub fn reason(self) -> String {
        match self {
            Blocked::NotLoaded => "Your character is not loaded.".into(),
            Blocked::YouAreDown => "You are down.".into(),
            Blocked::Hostile => "An invader or other hostile player is in the session. Teleport is off until they leave.".into(),
            Blocked::TypesUnreadable => "Player types could not be read, so it cannot be checked that no invader is present.".into(),
            Blocked::MapUnknown => "The map area could not be read.".into(),
            Blocked::OtherRegion { you, them } => format!(
                "They are in another region (you {}, them {}). Cross-region teleport is not available yet.",
                map_name(you),
                map_name(them)
            ),
            Blocked::TooFar(m) => format!("They are {m} m away; teleport works up to {} m. Move closer first.", MAX_DISTANCE as u32),
            Blocked::Cooldown(s) => format!("Wait {s} s."),
            Blocked::NotOpenWorld => "Teleport to a far friend works only while you are in the open world.".into(),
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

/// Whether the local player may move next to `target` right now (near teleport).
pub fn check(snap: &Snapshot, target: &Player, last: Option<Instant>, now: Instant) -> Result<(), Blocked> {
    let local = ready(snap, last, now)?;
    let plausible = |id: u32| (10..=99).contains(&region(id));
    match (local.map_id.filter(|&m| plausible(m)), target.map_id.filter(|&m| plausible(m))) {
        (Some(a), Some(b)) if region(a) == region(b) => {},
        (Some(you), Some(them)) => return Err(Blocked::OtherRegion { you, them }),
        // Seamless Co-op leaves remote players' map id at 0xFFFFFFFF. Their
        // physics position is still in our frame (verified in game: 3843 m
        // shown, about 3.5 km real), so the distance check below decides.
        (Some(_), None) => {},
        (None, _) => return Err(Blocked::MapUnknown),
    }
    let d = distance(target.position, local.position);
    if d > MAX_DISTANCE {
        return Err(Blocked::TooFar(d as u32));
    }
    Ok(())
}

/// World position of a point in an open-world block: tile * 256 + block position.
pub fn world_position(map: u32, block: Vec3) -> Option<Vec3> {
    let [area, x, z, d] = map.to_be_bytes();
    (OPEN_WORLD.contains(&area) && d == 0).then(|| [x as f32 * TILE + block[0], block[1], z as f32 * TILE + block[2]])
}

/// How to reach a far friend: warp to `grace`, then move next to them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FarPlan {
    pub grace: Grace,
    /// From the grace to the friend (meters).
    pub grace_to_friend: f32,
}

/// Plan a far teleport to `target` (use when [`check`] says `TooFar`).
pub fn plan_far(snap: &Snapshot, target: &Player, last: Option<Instant>, now: Instant) -> Result<FarPlan, Blocked> {
    let local = ready(snap, last, now)?;
    let map = local.map_id.ok_or(Blocked::MapUnknown)?;
    let block = local.block_position.ok_or(Blocked::MapUnknown)?;
    let here = world_position(map, block).ok_or(Blocked::NotOpenWorld)?;
    let friend: Vec3 = std::array::from_fn(|i| here[i] + target.position[i] - local.position[i]);
    if !friend.iter().all(|c| c.is_finite()) || distance(here, friend) > MAX_WORLD_DISTANCE {
        return Err(Blocked::MapUnknown);
    }
    let area = region(map);
    GRACES
        .iter()
        .filter(|g| region(g.map) == area)
        .filter_map(|g| Some((*g, distance(world_position(g.map, g.pos)?, friend))))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(grace, grace_to_friend)| FarPlan { grace, grace_to_friend })
        .ok_or(Blocked::NoGrace)
}

/// Whether the local player stands at `grace` (after a warp).
pub fn at_grace(local: &Player, grace: &Grace) -> bool {
    local.map_id == Some(grace.map) && local.block_position.is_some_and(|p| distance(p, grace.pos) <= ARRIVAL_RADIUS)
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
        Snapshot { local: Some(local), others, camera: None, problem: None }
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
    fn neighbouring_open_world_tile_is_allowed() {
        // m60_44_36_00 vs m60_45_36_00: same region, next tile, 156 m away.
        let friend = player(2, chr_type::WHITE_PHANTOM, 0x3C2D_2400, [156.0, 0.0, 0.0], 800);
        let s = snap(player(1, chr_type::LOCAL, MAP, [0.0; 3], 900), vec![friend.clone()]);
        assert_eq!(check(&s, &friend, None, Instant::now()), Ok(()));
    }

    #[test]
    fn too_far_and_unreadable_maps_block() {
        let friend = player(2, chr_type::WHITE_PHANTOM, MAP, [MAX_DISTANCE + 10.0, 0.0, 0.0], 800);
        let s = snap(player(1, chr_type::LOCAL, MAP, [0.0; 3], 900), vec![friend.clone()]);
        assert_eq!(check(&s, &friend, None, Instant::now()), Err(Blocked::TooFar(MAX_DISTANCE as u32 + 10)));
        // Our own map unreadable: refuse.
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
    fn map_names_use_the_game_notation() {
        assert_eq!(map_name(0x3C2A_2400), "m60_42_36_00");
        assert_eq!(map_name(0x0A00_0000), "m10_00_00_00");
    }

    #[test]
    fn other_region_and_being_down_block() {
        // Open world (m60) vs Stormveil (m10).
        let friend = player(2, chr_type::WHITE_PHANTOM, 0x0A00_0000, [10.0, 0.0, 0.0], 800);
        let s = snap(player(1, chr_type::LOCAL, MAP, [0.0; 3], 900), vec![friend.clone()]);
        assert_eq!(check(&s, &friend, None, Instant::now()), Err(Blocked::OtherRegion { you: MAP, them: 0x0A00_0000 }));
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
        // Standing on the same spot: any side, still at the right distance.
        let d = destination([3.0, 0.0, 3.0], [3.0, 0.0, 3.0]);
        assert!(((d[0] - 3.0).powi(2) + (d[2] - 3.0).powi(2)).sqrt() - SIDE_OFFSET < 1e-4);
    }

    #[test]
    fn world_position_uses_the_tile_grid() {
        // Grace 61443500: m60_44_35_00, block (-38.24, 74.57, 47.26).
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
    fn far_plan_needs_the_open_world_and_our_block_position() {
        let friend = player(2, chr_type::LOCAL, 0xFFFF_FFFF, [3000.0, 0.0, 0.0], 800);
        let mut you = player(1, chr_type::LOCAL, 0x0A00_0000, [0.0; 3], 900);
        you.block_position = Some([0.0; 3]);
        let s = snap(you, vec![friend.clone()]);
        assert_eq!(plan_far(&s, &friend, None, Instant::now()), Err(Blocked::NotOpenWorld));
        let s = snap(player(1, chr_type::LOCAL, MAP, [0.0; 3], 900), vec![friend.clone()]);
        assert_eq!(plan_far(&s, &friend, None, Instant::now()), Err(Blocked::MapUnknown));
    }

    #[test]
    fn arrival_at_grace() {
        let g = GRACES.iter().find(|g| g.row == 61443500).unwrap();
        let mut you = player(1, chr_type::LOCAL, g.map, [0.0; 3], 900);
        you.block_position = Some([-36.29, 74.53, 45.73]); // logged right after a real warp there
        assert!(at_grace(&you, g));
        you.block_position = Some([60.0, 74.0, 45.0]);
        assert!(!at_grace(&you, g));
    }

    #[test]
    fn grace_table_is_open_world_only() {
        assert!(GRACES.len() > 200);
        assert!(GRACES.iter().all(|g| OPEN_WORLD.contains(&region(g.map)) && g.map & 0xFF == 0));
    }
}
