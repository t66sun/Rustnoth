//! Route and destination marks available to the moving side.
use super::*;
use crate::visibility::HexVisibility;

mod continuation;
pub use continuation::PlannedPosition;

#[derive(Debug, PartialEq, Eq)]
pub struct MovePreview {
    /// Terrain movement cost on each step, including the origin.
    pub steps: Vec<(Hex, u32)>,
    /// Inclusive indices into steps. A zero first index means waiting for the next turn.
    pub turn_ends: Vec<usize>,
    pub defense: u8,
    pub capture: bool,
    pub zone_of_control: bool,
    pub hidden: bool,
}

impl MovePreview {
    /// Consecutive legs share their boundary hex, just like the native arrows.
    pub fn legs(&self) -> impl Iterator<Item = &[(Hex, u32)]> {
        self.turn_ends.iter().scan(0, |start, &end| {
            let leg = &self.steps[*start..=end];
            *start = end;
            Some(leg)
        })
    }
}

/// A friend may be crossed but cannot be the end-of-turn stopping hex. If the
/// chosen path runs out of points on one, start the next leg at the preceding
/// vacancy and count its entry costs again from there.
fn turn_ends(
    steps: &[(Hex, u32)],
    mut remaining: u32,
    fresh: u32,
    vacant: impl Fn(Hex) -> bool,
    controlled: impl Fn(Hex) -> bool,
) -> Option<Vec<usize>> {
    let mut ends = Vec::new();
    let mut start = 0;
    while start < steps.len() - 1 {
        let mut stop = start;
        for (index, &(hex, cost)) in steps.iter().enumerate().skip(start + 1) {
            if cost > remaining { break; }
            remaining -= cost;
            if vacant(hex) { stop = index; }
            if remaining == 0 || controlled(hex) { break; }
        }
        if stop == start && !ends.is_empty() { return None; }
        ends.push(stop);
        start = stop;
        remaining = fresh;
    }
    Some(ends)
}

#[test]
fn planned_legs_wait_for_costly_terrain_and_end_at_visible_enemy_control() {
    let steps = [1, 1, 3, 1, 1, 1].into_iter().enumerate()
        .map(|(x, cost)| (Hex { x: x as i32, y: 0 }, cost))
        .collect::<Vec<_>>();
    let stops = |budget, zoc: i32| turn_ends(&steps, budget, 4, |_| true, |hex| hex.x == zoc);
    assert_eq!(stops(3, -1), Some(vec![1, 3, 5]));
    assert_eq!(stops(3, 2), Some(vec![1, 2, 5]));
    assert_eq!(stops(0, 2), Some(vec![0, 2, 5]));
}

/// Identity for a pending order in case an event replaces the unit at its origin.
#[derive(PartialEq, Eq)]
pub struct PlannedMover(u64);

impl FixedMatch<'_> {
    pub fn planned_mover(&self, from: Hex) -> Option<PlannedMover> {
        let MatchState::Playing(turn) = self.state else { return None };
        let unit = self.scenario.board.unit_at(from)?;
        (unit.side == turn.side).then_some(PlannedMover(unit.serial))
    }

    pub fn move_preview(&self, from: Hex, to: Hex) -> Option<MovePreview> {
        self.preview_route(from, to, None)
    }

    /// A whiteboard order may outlive the current turn. The normal movement
    /// action continues to accept only a single legal leg.
    pub fn planning_preview(&self, from: Hex, to: Hex) -> Option<MovePreview> {
        let MatchState::Playing(turn) = self.state else { return None };
        let unit = self.scenario.board.unit_at(from)?;
        if unit.side != turn.side || unit.petrified { return None; }
        self.preview_route(from, to, Some(unit.max_movement().max(0) as u32))
    }

    fn preview_route(&self, from: Hex, to: Hex, refill: Option<u32>) -> Option<MovePreview> {
        let MatchState::Playing(turn) = self.state else {
            return None;
        };
        if from == to {
            return None;
        }
        // The route search checks every entry but starts at the mover even in shroud.
        if !matches!(self.visibility_at(turn.side, from), Some(HexVisibility::Visible | HexVisibility::Fogged)) {
            return None;
        }
        let route = self.route_in_view(turn.side, from, to, refill).ok()?;
        self.describe_route(turn, from, to, route, refill)
    }

    fn describe_route(&self, turn: Turn, from: Hex, to: Hex, route: Vec<(Hex, u32)>, refill: Option<u32>) -> Option<MovePreview> {
        let board = &self.scenario.board;
        let unit = board.unit_at(from)?;
        let map = board.map();
        let steps = route
            .into_iter()
            .map(|(hex, _)| {
                let code = map.terrain_at(hex)?;
                let cost = self
                    .rules
                    .walking_cost(unit, code)
                    .map_or(99, NonZeroU32::get);
                Some((
                    hex,
                    if unit.slowed {
                        cost.saturating_mul(2)
                    } else {
                        cost
                    },
                ))
            })
            .collect::<Option<Vec<_>>>()?;
        let terrain = map.terrain_at(to)?;
        let inherited = self
            .rules
            .movement
            .get(&unit.unit_type.movement_type)
            .map(|m| &m.defense);
        let hit = unit.unit_type.defense_overrides.hit_chance_with_fallback(
            self.rules.terrain,
            terrain,
            inherited,
        );
        let occupant = |hex| board.unit_at(hex).filter(|other| {
            other.side == turn.side
                || (self.visibility_at(turn.side, hex) == Some(HexVisibility::Visible)
                    && self.unit_visible_on_known_hex(turn.side, hex))
        });
        let sides = &self.scenario.sides;
        let enemy = |hex| occupant(hex).filter(|other| {
            sides[turn.side - 1].is_enemy(&sides[other.side - 1])
        });
        let controlled = |at: Hex| !unit.unit_type.skirmisher
            && at.neighbors().filter_map(enemy).any(UnitState::emits_zoc);
        let turn_ends = match refill {
            Some(fresh) => turn_ends(&steps, unit.movement_left().max(0) as u32, fresh,
                |hex| occupant(hex).is_none(), controlled)?,
            None => vec![steps.len() - 1],
        };
        let zone_of_control = controlled(to);
        let hidden = !unit.unit_type.hiding.is_empty() && to.neighbors().find_map(enemy).is_none() && unit.hides_on(
            terrain,
            self.lawful_bonus_in_view(turn.round, to, |hex| occupant(hex).is_some()),
            false,
        );
        Some(MovePreview {
            steps,
            turn_ends,
            defense: 100u8.saturating_sub(hit),
            // Own village ownership is known even in fog.
            capture: self.rules.terrain.features(terrain).village
                && self.village_owners.get(&to) != Some(&turn.side),
            zone_of_control,
            hidden,
        })
    }
}
