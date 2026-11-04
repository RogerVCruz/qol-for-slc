//! Teleport to a friend inside the loaded area: the rules, kept free of game
//! access so they can be unit-tested.
//!
//! Version 1 moves the local character to a friend the game has loaded near
//! you, in the same region (open world, or the same legacy dungeon) and
//! within `MAX_DISTANCE`. Both characters are then in the same loaded physics
//! world. Cross-region teleport needs the game's own warp function and is not
//! done yet.
//!
//! Map ids are `mAA_BB_CC_DD` packed as bytes `0xAABBCCDD`: AA is the region
//! (60 = open world), BB/CC the tile. Requiring the whole id to match (the
//! first version) refused friends on a neighbouring open-world tile.

use std::time::{Duration, Instant};

use crate::game::{Player, Snapshot, Vec3, chr_type};

pub const COOLDOWN: Duration = Duration::from_secs(5);
/// Farthest teleport allowed (meters).
pub const MAX_DISTANCE: f32 = 350.0;
/// Land this far from the friend (meters), on the side you came from.
const SIDE_OFFSET: f32 = 1.2;
/// Start slightly above their feet so you do not clip into the ground.
const LIFT: f32 = 0.5;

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
        }
    }
}

/// Whether the local player may teleport to `target` right now.
pub fn check(snap: &Snapshot, target: &Player, last: Option<Instant>, now: Instant) -> Result<(), Blocked> {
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
    let plausible = |id: u32| (10..=99).contains(&region(id));
    match (local.map_id.filter(|&m| plausible(m)), target.map_id.filter(|&m| plausible(m))) {
        (Some(a), Some(b)) if region(a) == region(b) => {},
        (Some(you), Some(them)) => return Err(Blocked::OtherRegion { you, them }),
        _ => return Err(Blocked::MapUnknown),
    }
    let d = target.position.iter().zip(local.position).map(|(a, b)| (a - b) * (a - b)).sum::<f32>().sqrt();
    if d > MAX_DISTANCE {
        return Err(Blocked::TooFar(d as u32));
    }
    if let Some(t) = last {
        let since = now.saturating_duration_since(t);
        if since < COOLDOWN {
            return Err(Blocked::Cooldown((COOLDOWN - since).as_secs_f32().ceil() as u64));
        }
    }
    Ok(())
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
        Player { id, name: format!("p{id}"), position: pos, hp: Some((hp, 1000)), fp: None, chr_type: Some(t), map_id: Some(map) }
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
        let friend = player(2, chr_type::WHITE_PHANTOM, 0xFFFF_FFFF, [10.0, 0.0, 0.0], 800);
        let s = snap(player(1, chr_type::LOCAL, MAP, [0.0; 3], 900), vec![friend.clone()]);
        assert_eq!(check(&s, &friend, None, Instant::now()), Err(Blocked::MapUnknown));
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
}
