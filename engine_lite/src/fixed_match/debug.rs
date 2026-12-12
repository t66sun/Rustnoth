use super::{FixedMatch, Hex, MatchError, MatchState};

impl FixedMatch<'_> {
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
