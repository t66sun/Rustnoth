use super::{FixedMatch, Hex, MatchError, MatchState};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DebugUnit {
    pub type_id: String,
    pub female: bool,
    pub variation: String,
}

impl FixedMatch<'_> {
    pub fn debug_create(&mut self, at: Hex, choice: &DebugUnit) -> Result<bool, MatchError> {
        use crate::starting_units::{StartingRoll, authored_unit};
        let MatchState::Playing(turn) = self.state else { return Ok(false) };
        let Some(view) = self.observation_for(turn.side) else { return Ok(false) };
        if !view.tiles.iter().any(|tile| tile.position == at && tile.visible) { return Ok(false); }
        let board = &mut self.scenario.board;
        if board.unit_at(at).is_some() && !view.units.iter().any(|unit| unit.position == at) {
            return Ok(false);
        }
        let Some(kind) = board.unit_type(&choice.type_id) else { return Ok(false) };
        if !super::supports_unit(kind) || !kind.allowed_genders().contains(&choice.female)
            || !choice.variation.is_empty() && !kind.variation_ids().any(|id| id == choice.variation)
        {
            return Ok(false);
        }
        let mut cfg = crate::wml::Node::default();
        cfg.set_literal("gender", if choice.female { "female" } else { "male" });
        cfg.set_literal("variation", &choice.variation);
        let unit = authored_unit(&cfg, turn.side, &choice.type_id, Some(at), false, false);
        let roll = StartingRoll::read(&cfg, &unit);
        board.remove_casualty(at);
        board.place_event_unit(unit, &roll, &mut self.rng).map_err(MatchError::OpeningUnit)?;
        self.commit_deferred_sight(turn.side);
        self.fire_unit_event("unit_placed", at)?;
        if self.scenario.board.unit_at(at).is_some() {
            self.capture_village(turn.side, at)?;
        }
        self.update_side_sight(turn.side, false);
        self.check_victory()?;
        Ok(true)
    }

    pub fn debug_teleport(&mut self, from: Hex, to: Hex) -> Result<bool, MatchError> {
        let MatchState::Playing(turn) = self.state else { return Ok(false) };
        let Some(view) = self.observation_for(turn.side) else { return Ok(false) };
        if !view.units.iter().any(|u| u.position == from)
            || !view.tiles.iter().any(|tile| tile.position == to && tile.visible)
            || self.scenario.board.unit_at(to).is_some()
        {
            return Ok(false);
        }
        let Some(unit) = self.scenario.board.unit_at(from) else { return Ok(false) };
        let (serial, side, remaining) = (unit.serial, unit.side, unit.moves_left);
        self.commit_deferred_sight(turn.side);
        self.fire_units_event("exit_hex", from, Some(to))?;
        if self.scenario.board.unit_at(from).is_none_or(|unit| unit.serial != serial)
            || self.scenario.board.unit_at(to).is_some()
        {
            return Ok(true);
        }
        self.scenario.board.finish_walk(from, to, remaining as u32, from.direction_to(to));
        self.update_side_sight(side, false);
        self.fire_units_event("enter_hex", to, Some(from))?;
        if self.scenario.board.unit_at(to).is_some_and(|unit| unit.serial == serial) {
            if self.capture_village(side, to)? { self.scenario.board.stop_movement(to); }
            self.fire_units_event("moveto", to, Some(from))?;
        }
        self.check_victory()?;
        Ok(true)
    }

    pub fn debug_kill(&mut self, at: Hex) -> Result<bool, MatchError> {
        let MatchState::Playing(turn) = self.state else { return Ok(false) };
        let Some(view) = self.observation_for(turn.side) else { return Ok(false) };
        if !view.units.iter().any(|u| u.position == at) { return Ok(false); }
        self.commit_deferred_sight(turn.side);
        let action = crate::scenario_events::kill::KillAction::at_event_hex();
        self.kill_units(action, Some(at))?;
        self.check_victory()?;
        Ok(true)
    }

    /// The local debug command is replayed separately from normal legal orders.
    pub fn debug_change_side(&mut self, at: Hex) -> Result<bool, MatchError> {
        let MatchState::Playing(turn) = self.state else { return Ok(false) };
        let Some(view) = self.observation_for(turn.side) else { return Ok(false) };
        let Some(tile) = view.tiles.iter().find(|t| t.position == at && t.visible) else {
            return Ok(false);
        };
        let sides = self.scenario.sides.len();
        if let Some(unit) = view.units.iter().find(|u| u.position == at) {
            let next = unit.side % sides + 1;
            self.scenario.board.change_unit_side(at, next);
            self.refog(unit.side);
            self.update_side_sight(next, false);
            self.capture_village(next, at)?;
        } else if self.rules.terrain.features(&tile.terrain).village {
            let owner = tile.village_owner.unwrap_or_default();
            if owner == sides {
                self.village_owners.remove(&at);
            } else {
                self.capture_village(owner + 1, at)?;
            }
        } else {
            return Ok(false);
        }
        self.last_move_reversible = false;
        Ok(true)
    }
}
