//! A whiteboard leg spends movement without revealing terrain or firing events.
use super::{FixedMatch, Hex, HexVisibility, MatchState, MovePreview};
use crate::movement::{MovementTile, Occupancy, reachable_with_teleports};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlannedPosition {
    origin: Hex,
    at: Hex,
    remaining: u32,
}

impl PlannedPosition {
    pub fn origin(&self) -> Hex { self.origin }
}

impl FixedMatch<'_> {
    /// Combine the actual entry costs of consecutive arrows for one owned unit.
    pub fn position_after<'a>(&self, legs: impl IntoIterator<Item = &'a MovePreview>) -> Option<PlannedPosition> {
        let MatchState::Playing(turn) = self.state else { return None };
        let mut legs = legs.into_iter().peekable();
        let origin = legs.peek()?.steps.first()?.0;
        let unit = self.scenario.board.unit_at(origin).filter(|u| u.side == turn.side)?;
        let mut remaining = unit.movement_left().max(0) as u32;
        let mut at = origin;
        for leg in legs {
            if leg.turn_ends.len() > 1 || leg.steps.first()?.0 != at { return None; }
            for &(_, cost) in leg.steps.iter().skip(1) {
                remaining = remaining.checked_sub(cost)?;
            }
            if leg.capture || leg.zone_of_control { remaining = 0; }
            at = leg.steps.last()?.0;
            if !matches!(self.visibility_at(turn.side, at), Some(HexVisibility::Visible | HexVisibility::Fogged)) {
                return None;
            }
        }
        Some(PlannedPosition { origin, at, remaining })
    }

    /// Reuse the current viewer's search mask, even if the future position
    /// would reveal other units. Only the mover's original tile is vacated.
    fn projected_search<T>(&self, p: PlannedPosition,
        search: impl FnOnce(&[Hex], &dyn Fn(Hex) -> Option<(MovementTile, u8)>) -> T,
    ) -> Option<T> {
        let MatchState::Playing(turn) = self.state else { return None };
        let board = &self.scenario.board;
        let unit = board.unit_at(p.origin).filter(|u| u.side == turn.side)?;
        let kind = unit.unit_type;
        let defense = self.rules.movement.get(&kind.movement_type).map(|m| &m.defense);
        let sides = &self.scenario.sides;
        let known = |hex| matches!(self.visibility_at(turn.side, hex),
            Some(HexVisibility::Visible | HexVisibility::Fogged));
        let visible = |hex| self.visibility_at(turn.side, hex) == Some(HexVisibility::Visible)
            && self.unit_visible_on_known_hex(turn.side, hex);
        let villages = self.teleport_villages(p.origin, unit, known, visible);
        board.search_walking_map(turn.side, p.origin,
            |terrain| self.rules.walking_cost(unit, terrain),
            |other| sides[turn.side - 1].is_enemy(&sides[other - 1]),
            known, visible,
            |_, tile_at| search(&villages, &|at| {
                let (mut tile, terrain) = tile_at(at)?;
                if at == p.origin { tile.occupancy = Occupancy::Empty; }
                let hit = kind.defense_overrides.hit_chance_with_fallback(self.rules.terrain, terrain, defense);
                Some((tile, hit))
            }),
        ).ok()
    }

    pub fn followup_preview(&self, p: PlannedPosition, to: Hex) -> Option<MovePreview> {
        let MatchState::Playing(turn) = self.state else { return None };
        let route = self.projected_search(p, |villages, tile_at| {
            crate::board::walk_route::find(p.at, to, p.remaining, None, villages, tile_at)
        })??;
        self.describe_route(turn, p.origin, to, route, None)
    }

    pub fn followup_destinations(&self, p: PlannedPosition) -> Vec<Hex> {
        self.projected_search(p, |villages, tile_at| {
            reachable_with_teleports(p.at, p.remaining, villages, |hex| Some(tile_at(hex)?.0))
                .into_keys().collect()
        }).unwrap_or_default()
    }
}
