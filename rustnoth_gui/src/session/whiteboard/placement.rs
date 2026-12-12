//! Keep unexecuted castle orders out of the battlefield and replay.
use super::{Action, FixedMatch, Hex, PlannedAction, Session, Whiteboard};

pub struct PlannedPlacement {
    pub to: Hex,
    pub unit_type: String,
    pub cost: i64,
}

impl PlannedPlacement {
    pub(super) fn action(&self) -> Action {
        Action::Recruit { unit_type: self.unit_type.clone(), to: self.to }
    }

    pub(super) fn affordable(&self, game: &FixedMatch<'_>, reserved: i64) -> bool {
        game.planned_recruit_cost(&self.unit_type, reserved).is_some()
    }
}

impl Whiteboard {
    pub fn placements(&self) -> impl Iterator<Item = &PlannedPlacement> {
        self.orders.iter().filter_map(|order| match order {
            PlannedAction::Placement(plan) => Some(plan),
            _ => None,
        })
    }

    pub fn reserved_gold(&self) -> i64 {
        self.placements().map(|plan| plan.cost).sum()
    }

    pub fn can_place_at(&self, at: Hex) -> bool {
        !self.active || !self.placements().any(|plan| plan.to == at)
            && !self.moves().any(|plan| plan.stops_at(at))
    }
}

impl Session<'_> {
    /// All castle entry points share the same projected vacancies. Keep
    /// unaffordable rows in the dialog so the player gets the purse message.
    pub fn castle_actions(&self) -> impl Iterator<Item = &Action> + Clone {
        self.legal_actions().iter().filter(|action| match action {
            Action::Recruit { to, .. } => self.whiteboard.can_place_at(*to),
            Action::Recall { .. } => !self.whiteboard.active,
            _ => false,
        })
    }

    pub fn can_pay_recruit(&self, unit_type: &str) -> bool {
        self.game.planned_recruit_cost(unit_type, self.whiteboard.reserved_gold()).is_some()
    }

    pub fn plan_recruit(&mut self, action: Action) -> bool {
        if !self.whiteboard.active || !self.castle_actions().any(|option| *option == action) {
            return false;
        }
        let Action::Recruit { to, unit_type } = action else { return false };
        let Some(cost) = self.game.planned_recruit_cost(&unit_type, self.whiteboard.reserved_gold()) else {
            return false;
        };
        self.whiteboard.store(PlannedAction::Placement(PlannedPlacement { to, unit_type, cost }));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::whiteboard::AfterMoves;
    use engine_lite::scenario_bundle::Bundle;

    fn castle() -> Bundle {
        Bundle::parse(br#"
[terrain_type]
id=keep
string=Kh
recruit_from=yes
recruit_onto=yes
[/terrain_type]
[terrain_type]
id=castle
string=Ch
recruit_onto=yes
[/terrain_type]
[units]
    [unit_type]
        id=Guard
        hitpoints=30
        cost=14
        movement=5
        [movement_costs]
            castle=1
            keep=1
        [/movement_costs]
    [/unit_type]
[/units]
[scenario]
    map_data="Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv
Xv,1 Kh,Ch,Ch,Ch,Ch,2 Kh,Xv
Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv"
    [side]
        type=Guard
        gold=28
        recruit=Guard
    [/side]
    [side]
        type=Guard
    [/side]
[/scenario]"#).unwrap()
    }

    fn recruit(to: Hex) -> Action {
        Action::Recruit { to, unit_type: "Guard".into() }
    }

    #[test]
    fn planned_recruits_reserve_space_and_gold_but_only_execution_changes_the_army() {
        let bundle = castle();
        let mut session = Session::new(bundle.start(7, |_| unreachable!()).unwrap());
        let leader = Hex { x: 0, y: 0 };
        let a = Hex { x: 1, y: 0 };
        let b = Hex { x: 2, y: 0 };
        let c = Hex { x: 3, y: 0 };
        assert!(!session.plan_recruit(recruit(a)));
        session.whiteboard.active = true;
        assert!(session.plan_move(leader, a));
        assert!(!session.plan_recruit(recruit(a)));
        session.whiteboard.delete(None, Some(a));
        assert!(session.plan_recruit(recruit(a)));
        assert!(!session.plan_recruit(recruit(a)));
        assert!(!session.plan_move(leader, a));
        assert!(!session.castle_actions().any(|action| action == &recruit(a)));
        assert!(session.plan_recruit(recruit(b)));
        assert_eq!(session.whiteboard.numbering().collect::<Vec<_>>(), [(1, a), (2, b)]);
        assert_eq!(session.whiteboard.reserved_gold(), 28);
        assert!(session.legal_actions().contains(&recruit(c)));
        assert!(!session.plan_recruit(recruit(c)));
        assert!(!session.can_pay_recruit("Guard"));
        session.whiteboard.delete(None, Some(a));
        assert_eq!(session.whiteboard.reserved_gold(), 14);
        assert!(session.can_pay_recruit("Guard"));
        assert!(session.plan_recruit(recruit(c)));
        let view = session.observation().unwrap();
        assert_eq!(view.gold, Some(28));
        assert!(!view.units.iter().any(|unit| [a, b, c].contains(&unit.position)));
        assert!(session.statistics().unwrap().recruits.kinds.is_empty());
        assert!(session.history().is_empty());
        session.whiteboard.start_batch(AfterMoves::Stop);
        for (at, gold) in [(b, 14), (c, 0)] {
            let order = session.whiteboard.next_batch_action().unwrap().action;
            assert_eq!(order, recruit(at));
            session.apply(order).unwrap();
            assert_eq!(session.whiteboard.reserved_gold(), gold);
            assert_eq!(session.observation().unwrap().gold, Some(gold));
            assert!(session.observation().unwrap().units.iter().any(|unit| unit.position == at));
        }
        assert!(session.whiteboard.next_batch_action().is_none());
        assert_eq!(session.statistics().unwrap().recruits.kinds["Guard"], 2);
        assert_eq!(session.history().len(), 2);
    }

    #[test]
    fn spending_elsewhere_revalidates_the_remaining_recruits_in_queue_order() {
        let bundle = castle();
        let mut session = Session::new(bundle.start(7, |_| unreachable!()).unwrap());
        let a = Hex { x: 1, y: 0 };
        let b = Hex { x: 2, y: 0 };
        let c = Hex { x: 3, y: 0 };
        session.whiteboard.active = true;
        assert!(session.plan_recruit(recruit(a)));
        assert!(session.plan_recruit(recruit(b)));
        session.whiteboard.reorder(Some(b), true);
        session.whiteboard.start_batch(AfterMoves::EndTurn);
        session.apply(recruit(c)).unwrap();
        assert_eq!(session.whiteboard.reserved_gold(), 14);
        assert_eq!(session.whiteboard.numbering().collect::<Vec<_>>(), [(1, b)]);
        assert!(session.whiteboard.next_batch_action().is_none());
        let order = session.whiteboard.take_action(None, Some(b)).unwrap().action;
        assert_eq!(order, recruit(b));
        session.apply(order).unwrap();
        assert_eq!(session.observation().unwrap().gold, Some(0));
    }
}
