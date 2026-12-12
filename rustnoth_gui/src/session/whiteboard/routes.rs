use super::{Action, FixedMatch, Hex, MovePreview, PlannedAction, PlannedMove, Turn, Whiteboard};

#[cfg(test)]
mod tests;

impl PlannedMove {
    pub(super) fn new(game: &FixedMatch<'_>, legal: &[Action], from: Hex, to: Hex) -> Option<Self> {
        let mover = game.planned_mover(from)?;
        let route = if legal.contains(&Action::Move { from, to }) {
            game.move_preview(from, to)?
        } else {
            game.planning_preview(from, to)?
        };
        let plan = Self { mover, from, to, route };
        (plan.waiting() || legal.contains(&plan.action())).then_some(plan)
    }

    pub(super) fn first_stop(&self) -> Hex {
        self.route.steps[self.route.turn_ends[0]].0
    }

    pub(super) fn waiting(&self) -> bool {
        self.route.turn_ends[0] == 0
    }

    pub(super) fn stops_at(&self, at: Hex) -> bool {
        self.route.turn_ends.iter().any(|&index| self.route.steps[index].0 == at)
    }

    pub(super) fn conflicts(&self, other: &Self) -> bool {
        // A unit still occupies its destination after the shorter route ends.
        let turns = self.route.turn_ends.len().max(other.route.turn_ends.len());
        let stop = |plan: &Self, turn: usize| plan.route.turn_ends.get(turn)
            .map_or(plan.to, |&index| plan.route.steps[index].0);
        (0..turns).any(|turn| stop(self, turn) == stop(other, turn))
    }

    /// Keep a zero-length leg for the rest of this turn. If the command is
    /// interrupted, refresh won't find the mover at this stop and discards it.
    pub(super) fn defer_remainder(&mut self) {
        self.from = self.first_stop();
        let end = self.route.turn_ends[0];
        self.route.steps.drain(..end);
        for index in &mut self.route.turn_ends {
            *index -= end;
        }
    }

    pub(super) fn rebuild(&mut self, game: &FixedMatch<'_>, legal: &[Action]) -> bool {
        let Some(current) = Self::new(game, legal, self.from, self.to) else { return false };
        if current.mover != self.mover { return false; }
        *self = current;
        true
    }
}

impl PlannedAction {
    pub(super) fn ready(&self) -> bool {
        !matches!(self, Self::Move(plan) if plan.waiting())
    }
}

impl Whiteboard {
    /// Queued destinations stay visible. Hovering adds a temporary ghost only while planning.
    pub fn ghost_routes<'a>(&'a self, hovered: Option<&'a MovePreview>) -> impl Iterator<Item = &'a MovePreview> {
        self.moves().map(|plan| &plan.route).chain(hovered.filter(|_| self.active))
    }

    pub fn has_ready(&self) -> bool {
        self.orders.iter().any(PlannedAction::ready)
    }

    /// Park future legs outside the list used for rendering, targeting and
    /// keyboard dispatch until the same side can issue orders again.
    pub(super) fn change_turn(&mut self, turn: Option<Turn>, game: &FixedMatch<'_>, legal: &[Action]) {
        if let Some(owner) = self.turn {
            for order in self.orders.drain(..) {
                if let PlannedAction::Move(plan) = order && plan.waiting() {
                    self.later.entry(owner.side).or_default().push(plan);
                }
            }
        }
        self.active = false;
        self.stop_batch();
        self.turn = turn;
        let Some(turn) = turn else { return };
        if let Some(routes) = self.later.remove(&turn.side) {
            for mut plan in routes {
                if !plan.rebuild(game, legal) || self.moves().any(|other| plan.conflicts(other)) {
                    continue;
                }
                self.orders.push(PlannedAction::Move(plan));
            }
        }
    }
}
