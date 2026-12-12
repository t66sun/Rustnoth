use super::{FixedMatch, Hex, MatchError, MatchState};

impl FixedMatch<'_> {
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
