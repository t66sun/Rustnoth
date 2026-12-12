//! A continuation starts on the previous arrow's landing hex. The board
//! itself doesn't change until the player executes the first arrow.
use super::{FixedMatch, Hex, PlannedAction, PlannedMove, Whiteboard};
use engine_lite::fixed_match::move_preview::PlannedPosition;

impl Whiteboard {
    fn preceding_moves(&self, mut at: Hex) -> impl Iterator<Item = &PlannedMove> {
        self.orders.iter().rev().filter_map(move |order| match order {
            PlannedAction::Move(plan) if plan.to == at => {
                at = plan.from;
                Some(plan)
            }
            _ => None,
        })
    }

    pub fn source_of(&self, at: Hex) -> Hex {
        self.preceding_moves(at).last().map_or(at, |plan| plan.from)
    }

    pub fn ghost_at(&self, at: Hex) -> bool {
        self.active && self.preceding_moves(at).next().is_some_and(|plan| plan.route.turn_ends.len() == 1)
            && !self.orders.iter().any(|order| order.origin() == at)
    }

    pub(in crate::session) fn available_for_followup(&self, position: PlannedPosition, to: Hex) -> bool {
        position.origin() != to && self.can_place_at(to)
    }

    pub(in crate::session) fn projected(&self, game: &FixedMatch<'_>, at: Hex) -> Option<PlannedPosition> {
        let legs: Vec<_> = self.preceding_moves(at).map(|plan| &plan.route).collect();
        game.position_after(legs.into_iter().rev())
    }

    pub(super) fn first_dependency(&self, mut index: usize) -> usize {
        while let Some(previous) = self.orders[..index].iter().rposition(|order|
            matches!(order, PlannedAction::Move(plan) if plan.to == self.orders[index].origin())
        ) {
            index = previous;
        }
        index
    }

    pub(super) fn discard(&mut self, index: usize) {
        let PlannedAction::Move(removed) = self.orders.remove(index) else { return };
        let mut dependent = Some(removed.to);
        self.orders.retain(|order| {
            if Some(order.origin()) != dependent { return true; }
            dependent = match order {
                PlannedAction::Move(plan) => Some(plan.to),
                _ => None,
            };
            false
        });
    }
}

impl PlannedMove {
    pub(super) fn followup(game: &FixedMatch<'_>, position: PlannedPosition, from: Hex, to: Hex) -> Option<Self> {
        // The physical origin is reserved as the anchor of this unit's queue.
        if position.origin() == to { return None; }
        Some(Self {
            mover: game.planned_mover(position.origin())?,
            from, to,
            route: game.followup_preview(position, to)?,
        })
    }
}

impl PlannedAction {
    pub(super) fn refresh_after(&mut self, game: &FixedMatch<'_>, position: PlannedPosition) -> bool {
        if let Self::Attack { preview, .. } = self
            && !preview.matches_from(game, position.origin()) {
            return false;
        }
        match self {
            Self::Move(plan) | Self::Attack { approach: Some(plan), .. } => {
                let Some(next) = PlannedMove::followup(game, position, plan.from, plan.to) else { return false };
                if next.mover != plan.mover { return false; }
                *plan = next;
                true
            }
            Self::Attack { approach: None, .. } => true,
            Self::Placement(_) => false,
        }
    }
}
