//! Keep unexecuted castle orders out of the battlefield and replay.
use super::{Action, FixedMatch, Hex, PlannedAction, Session, Whiteboard};

pub struct PlannedPlacement {
    pub to: Hex,
    pub unit_type: String,
    pub cost: i64,
    unit_id: Option<String>,
    leaders: Vec<Hex>,
}

impl PlannedPlacement {
    pub(super) fn action(&self) -> Action {
        match &self.unit_id {
            Some(id) => Action::Recall { unit_id: id.clone(), to: self.to },
            None => Action::Recruit { unit_type: self.unit_type.clone(), to: self.to },
        }
    }

    pub(super) fn affordable(&mut self, game: &FixedMatch<'_>, reserved: i64) -> bool {
        self.leaders = game.placement_leaders(&self.action());
        if let Some(id) = &self.unit_id {
            let Some(veteran) = game.planned_recall(id, reserved) else { return false };
            self.cost = i64::from(veteran.cost);
            veteran.type_id.clone_into(&mut self.unit_type);
            true
        } else {
            game.planned_recruit_cost(&self.unit_type, reserved).is_some()
        }
    }

    fn supported(&self, preceding: &[PlannedAction], leaving: Option<Hex>) -> bool {
        self.leaders.iter().any(|&leader| Some(leader) != leaving
            && !preceding.iter().filter_map(PlannedAction::movement).any(|plan| plan.from == leader))
    }
}

impl Whiteboard {
    /// The leader may move after the recruit or recall has executed.
    pub fn leader_needed(&self, from: Hex) -> bool {
        self.orders.iter().enumerate().any(|(index, order)| {
            matches!(order, PlannedAction::Placement(plan) if plan.leaders.contains(&from)
                && !plan.supported(&self.orders[..index], Some(from)))
        })
    }

    pub(super) fn can_swap_placement(&self, first: usize, second: usize) -> bool {
        let (PlannedAction::Placement(plan), Some(movement)) =
            (&self.orders[first], self.orders[second].movement()) else { return true };
        plan.supported(&self.orders[..first], Some(movement.from))
    }

    fn queue_placement(&mut self, plan: PlannedPlacement) -> bool {
        if !plan.supported(&self.orders, None) { return false; }
        self.store(PlannedAction::Placement(plan));
        true
    }

    pub fn placements(&self) -> impl Iterator<Item = &PlannedPlacement> {
        self.orders.iter().filter_map(|order| match order {
            PlannedAction::Placement(plan) => Some(plan),
            _ => None,
        })
    }

    pub fn reserved_gold(&self) -> i64 {
        self.placements().map(|plan| plan.cost).sum()
    }

    fn recall_reserved(&self, id: &str) -> bool {
        self.placements().any(|plan| plan.unit_id.as_deref() == Some(id))
    }

    pub fn can_place_at(&self, at: Hex) -> bool {
        !self.active || !self.placements().any(|plan| plan.to == at)
            && !self.moves().any(|plan| plan.stops_at(at))
    }
}

impl Session<'_> {
    /// Keep the Recall command visible even when all veterans are already planned.
    pub fn castle_entries(&self) -> impl Iterator<Item = &Action> + Clone {
        self.legal_actions().iter().filter(|action| match action {
            Action::Recruit { to, .. } | Action::Recall { to, .. } => self.whiteboard.can_place_at(*to),
            _ => false,
        })
    }

    /// Choose destinations using the future roster. Keep unaffordable rows in
    /// the dialog so the player gets the purse message.
    pub fn castle_actions(&self) -> impl Iterator<Item = &Action> + Clone {
        self.castle_entries().filter(|action| !matches!(action,
            Action::Recall { unit_id, .. } if self.whiteboard.recall_reserved(unit_id)))
    }

    pub fn can_pay_recruit(&self, unit_type: &str) -> bool {
        self.game.planned_recruit_cost(unit_type, self.whiteboard.reserved_gold()).is_some()
    }

    pub fn plan_recruit(&mut self, action: Action) -> bool {
        if !self.whiteboard.active || !self.castle_actions().any(|option| *option == action) {
            return false;
        }
        let leaders = self.game.placement_leaders(&action);
        let Action::Recruit { to, unit_type } = action else { return false };
        let Some(cost) = self.game.planned_recruit_cost(&unit_type, self.whiteboard.reserved_gold()) else {
            return false;
        };
        self.whiteboard.queue_placement(PlannedPlacement { to, unit_type, cost, unit_id: None, leaders })
    }

    /// The future recall list omits planned veterans without changing the real roster.
    pub fn recall_option(&self, id: &str) -> Option<engine_lite::fixed_match::RecallInfo<'_>> {
        if self.whiteboard.recall_reserved(id) { return None; }
        self.recall_info(id)
    }

    /// Return an immediate command outside planning, or the required fee on shortfall.
    pub fn request_recall(&mut self, unit_id: String, to: Hex) -> Result<Option<Action>, i32> {
        if !self.castle_actions().any(|option| matches!(option,
            Action::Recall { unit_id: id, to: at } if *id == unit_id && *at == to)) {
            return Ok(None);
        }
        let Some(veteran) = self.game.planned_recall(&unit_id, self.whiteboard.reserved_gold()) else {
            return self.recall_info(&unit_id).map_or(Ok(None), |unit| Err(unit.cost));
        };
        if !self.whiteboard.active {
            return Ok(Some(Action::Recall { unit_id, to }));
        }
        let leaders = self.game.placement_leaders(&Action::Recall { unit_id: unit_id.clone(), to });
        self.whiteboard.queue_placement(PlannedPlacement {
            to,
            unit_type: veteran.type_id.to_owned(),
            cost: i64::from(veteran.cost),
            unit_id: Some(unit_id),
            leaders,
        });
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::whiteboard::AfterMoves;
    use engine_lite::scenario_bundle::Bundle;

    fn castle() -> Bundle {
        castle_with("")
    }

    fn castle_with(extra: &str) -> Bundle {
        let source = format!(r#"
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
Xv,1 Kh,Ch,Ch,Ch,Kh,2 Kh,Xv
Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv"
    [side]
        type=Guard
        gold=28
        recruit=Guard
        recall_cost=18
        {extra}
        [unit]
            placement=recall
            id=first
            type=Guard
            recall_cost=10
            experience=7
        [/unit]
        [unit]
            placement=recall
            id=second
            type=Guard
        [/unit]
    [/side]
    [side]
        type=Guard
    [/side]
[/scenario]"#);
        Bundle::parse(source.as_bytes()).unwrap()
    }

    fn recruit(to: Hex) -> Action {
        Action::Recruit { to, unit_type: "Guard".into() }
    }

    #[test]
    fn the_only_leader_must_wait_for_recruits_and_recalls_before_leaving() {
        let bundle = castle();
        let mut session = Session::new(bundle.start(7, |_| unreachable!()).unwrap());
        let at = |x| Hex { x, y: 0 };
        session.whiteboard.active = true;
        assert!(session.plan_recruit(recruit(at(2))));
        assert_eq!(session.request_recall("first".into(), at(3)), Ok(None));
        assert!(session.plan_move(at(0), at(1)));
        session.whiteboard.reorder(Some(at(1)), true);
        assert!(session.whiteboard.take_action(None, Some(at(1))).is_none());
        assert_eq!(session.whiteboard.numbering().collect::<Vec<_>>(),
            [(1, at(2)), (2, at(3)), (3, at(1))]);
        session.whiteboard.active = false;
        assert!(session.whiteboard.leader_needed(at(0)));
        assert!(!session.whiteboard.leader_needed(at(1)));
        session.whiteboard.start_batch(AfterMoves::Stop);
        for target in [at(2), at(3)] {
            let order = session.whiteboard.next_batch_action().unwrap().action;
            assert!(matches!(&order, Action::Recruit { to, .. } | Action::Recall { to, .. } if *to == target));
            session.apply(order).unwrap();
            assert_eq!(session.whiteboard.leader_needed(at(0)), target == at(2));
        }
        let movement = session.whiteboard.next_batch_action().unwrap().action;
        assert_eq!(movement, Action::Move { from: at(0), to: at(1) });
        session.apply(movement).unwrap();
    }

    #[test]
    fn a_second_leader_on_the_same_castle_can_cover_a_planned_recruit() {
        let bundle = castle_with("[unit]\nid=backup\ncanrecruit=yes\ntype=Guard\nx,y=5,1\n[/unit]");
        let mut session = Session::new(bundle.start(7, |_| unreachable!()).unwrap());
        let at = |x| Hex { x, y: 0 };
        session.whiteboard.active = true;
        assert!(session.plan_recruit(recruit(at(2))));
        assert!(!session.whiteboard.leader_needed(at(0)));
        assert!(!session.whiteboard.leader_needed(at(4)));
        session.whiteboard.active = false;
        session.apply(Action::Move { from: at(0), to: at(1) }).unwrap();
        assert!(session.whiteboard.leader_needed(at(4)));
        assert_eq!(session.whiteboard.reserved_gold(), 14);
        session.whiteboard.delete(None, Some(at(2)));
        assert!(!session.whiteboard.leader_needed(at(4)));
    }

    #[test]
    fn planned_recalls_reserve_each_veteran_once_and_charge_only_when_executed() {
        let bundle = castle();
        let mut session = Session::new(bundle.start(7, |_| unreachable!()).unwrap());
        let a = Hex { x: 1, y: 0 };
        let b = Hex { x: 2, y: 0 };
        let recall = |id: &str, to| Action::Recall { unit_id: id.into(), to };
        assert_eq!(session.request_recall("first".into(), a), Ok(Some(recall("first", a))));
        session.whiteboard.active = true;
        assert_eq!(session.request_recall("first".into(), a), Ok(None));
        assert_eq!(session.whiteboard.reserved_gold(), 10);
        assert!(session.recall_option("first").is_none());
        assert_eq!(session.recall_info("first").unwrap().experience, 7);
        assert!(!session.castle_actions().any(|action| action == &recall("first", b)));
        assert!(!session.castle_actions().any(|action| action == &recall("second", a)));
        assert!(session.castle_actions().any(|action| action == &recall("second", b)));
        assert_eq!(session.request_recall("first".into(), b), Ok(None));
        assert!(!session.plan_recruit(recruit(a)));
        assert_eq!(session.whiteboard.numbering().collect::<Vec<_>>(), [(1, a)]);
        session.whiteboard.delete(None, Some(a));
        assert_eq!(session.whiteboard.reserved_gold(), 0);
        assert!(session.recall_option("first").is_some());
        assert_eq!(session.request_recall("second".into(), a), Ok(None));
        assert_eq!(session.whiteboard.reserved_gold(), 18);
        assert!(!session.can_pay_recruit("Guard"));
        assert_eq!(session.request_recall("first".into(), b), Ok(None));
        assert_eq!(session.whiteboard.reserved_gold(), 28);
        assert!(session.castle_entries().any(|action| matches!(action, Action::Recall { .. })));
        assert!(!session.castle_actions().any(|action| matches!(action, Action::Recall { .. })));
        assert_eq!(session.observation().unwrap().gold, Some(28));
        assert!(session.statistics().unwrap().recalls.kinds.is_empty());
        assert!(session.history().is_empty());

        session.whiteboard.start_batch(AfterMoves::Stop);
        for (id, at, gold) in [("second", a, 10), ("first", b, 0)] {
            let order = session.whiteboard.next_batch_action().unwrap().action;
            assert_eq!(order, recall(id, at));
            session.apply(order).unwrap();
            assert!(session.recall_info(id).is_none());
            assert_eq!(session.whiteboard.reserved_gold(), gold);
            assert_eq!(session.observation().unwrap().gold, Some(gold));
        }
        assert_eq!(session.statistics().unwrap().recalls.kinds["Guard"], 2);
        assert_eq!(session.history().len(), 2);
    }

    #[test]
    fn recruitment_and_recall_share_the_budget_and_stale_recalls_stop_execution() {
        let bundle = castle();
        let mut session = Session::new(bundle.start(7, |_| unreachable!()).unwrap());
        let a = Hex { x: 1, y: 0 };
        let b = Hex { x: 2, y: 0 };
        session.whiteboard.active = true;
        assert!(session.plan_recruit(recruit(a)));
        assert_eq!(session.request_recall("second".into(), b), Err(18));
        assert_eq!(session.whiteboard.reserved_gold(), 14);
        assert_eq!(session.request_recall("first".into(), b), Ok(None));
        assert_eq!(session.whiteboard.reserved_gold(), 24);
        session.whiteboard.start_batch(AfterMoves::EndTurn);
        session.apply(Action::Disband { unit_id: "first".into() }).unwrap();
        assert_eq!(session.whiteboard.reserved_gold(), 14);
        assert!(session.whiteboard.next_batch_action().is_none());
        assert_eq!(session.whiteboard.numbering().collect::<Vec<_>>(), [(1, a)]);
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
