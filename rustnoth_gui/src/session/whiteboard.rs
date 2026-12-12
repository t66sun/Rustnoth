//! Orders belong to the planning side. Only the current turn's legs are executable.
mod routes;
mod continuation;
use super::Session;
mod placement;
pub use placement::PlannedPlacement;
use engine_lite::{
    board::AttackChoice,
    fixed_match::{
        Action, FixedMatch, MatchState, attack_preview::AttackPreview,
        move_preview::{MovePreview, PlannedMover},
    },
    hex::Hex,
    turn::Turn,
};

pub struct PlannedMove {
    mover: PlannedMover,
    pub from: Hex,
    pub to: Hex,
    pub route: MovePreview,
}

impl PlannedMove {
    fn action(&self) -> Action { Action::Move { from: self.from, to: self.first_stop() } }

    fn refresh(&mut self, game: &FixedMatch<'_>, legal: &[Action]) -> bool {
        if game.planned_mover(self.from).as_ref() != Some(&self.mover) { return false; }
        if self.route.turn_ends.len() == 1 && !legal.contains(&self.action()) { return false; }
        self.waiting() || self.rebuild(game, legal)
    }
}

enum PlannedAction {
    Move(PlannedMove),
    Placement(PlannedPlacement),
    Attack {
        approach: Option<PlannedMove>,
        preview: AttackPreview,
        advancement: Option<String>,
    },
}

/// A move into attack range and its follow-up count as one whiteboard order.
pub struct Execution {
    pub action: Action,
    pub after_walk: Option<(AttackPreview, Option<String>)>,
    pub advancement: Option<String>,
}

impl Execution {
    fn single(action: Action) -> Self {
        Self { action, after_walk: None, advancement: None }
    }
}

impl PlannedAction {
    fn movement(&self) -> Option<&PlannedMove> {
        match self {
            Self::Move(plan) => Some(plan),
            Self::Placement(_) => None,
            Self::Attack { approach, .. } => approach.as_ref(),
        }
    }

    fn origin(&self) -> Hex {
        match self {
            Self::Move(plan) => plan.from,
            Self::Placement(plan) => plan.to,
            Self::Attack { approach, preview, .. } => approach.as_ref().map_or(preview.choice.from, |plan| plan.from),
        }
    }

    fn touches(&self, at: Hex) -> bool {
        self.origin() == at || self.movement().is_some_and(|plan| plan.stops_at(at))
            || matches!(self, Self::Attack { preview, .. } if preview.choice.to == at)
    }

    fn refresh(&mut self, game: &FixedMatch<'_>, legal: &[Action]) -> bool {
        match self {
            Self::Move(plan) => plan.refresh(game, legal),
            Self::Placement(plan) => legal.contains(&plan.action()),
            Self::Attack { approach: Some(plan), preview, .. } => {
                plan.refresh(game, legal) && plan.first_stop() == preview.choice.from
                    && preview.matches_from(game, plan.from)
            }
            Self::Attack { approach: None, preview, .. } => {
                legal.contains(&Action::Attack(preview.choice)) && preview.matches_current(game)
            }
        }
    }

    fn execute(self) -> Execution {
        match self {
            Self::Move(plan) => Execution::single(plan.action()),
            Self::Placement(plan) => Execution::single(plan.action()),
            Self::Attack { approach: Some(plan), preview, advancement } => Execution {
                action: plan.action(),
                after_walk: Some((preview, advancement)),
                advancement: None,
            },
            Self::Attack { approach: None, preview, advancement } => Execution {
                action: Action::Attack(preview.choice),
                after_walk: None,
                advancement,
            },
        }
    }
}

#[derive(Default)]
pub struct Whiteboard {
    pub active: bool,
    inverted: bool,
    orders: Vec<PlannedAction>,
    turn: Option<Turn>,
    batch: Option<AfterMoves>,
    later: std::collections::BTreeMap<usize, Vec<PlannedMove>>,
}

#[derive(Clone,Copy, PartialEq, Eq)]
pub enum AfterMoves { Stop, EndTurn }

impl Whiteboard {
    /// Tab temporarily reverses the current mode without removing any orders.
    pub fn invert_while_held(&mut self, pressed: bool, held: bool) {
        if (pressed && !self.inverted) || (!held && self.inverted) {
            self.active = !self.active;
            self.inverted = !self.inverted;
        }
    }

    pub fn is_empty(&self) -> bool { self.orders.is_empty() }

    /// The attack indicator is numbered at the attacker's staging hex.
    pub fn numbering(&self) -> impl Iterator<Item = (usize, Hex)> + '_ {
        self.orders.iter().enumerate().map(|(index, order)| {
            let at = order.movement().map_or_else(|| order.origin(), |plan| plan.to);
            (index + 1, at)
        })
    }

    pub(super) fn has_order_for(&self, at: Hex) -> bool {
        self.orders.iter().any(|order| order.origin() == at)
    }

    pub fn moves(&self) -> impl Iterator<Item = &PlannedMove> {
        self.orders.iter().filter_map(PlannedAction::movement)
    }

    pub fn attacks(&self) -> impl Iterator<Item = AttackChoice> + '_ {
        self.orders.iter().filter_map(|order| match order {
            PlannedAction::Attack { preview, .. } => Some(preview.choice),
            PlannedAction::Move(_) | PlannedAction::Placement(_) => None,
        })
    }

    fn store(&mut self, order: PlannedAction) {
        if let Some(index) = self.orders.iter().position(|other| other.origin() == order.origin()) {
            self.discard(index);
            self.orders.insert(index, order);
        } else {
            self.orders.push(order);
        }
    }

    fn target(&self, selected: Option<Hex>, hovered: Option<Hex>) -> Option<usize> {
        [selected, hovered].into_iter().flatten()
            .find_map(|at| self.orders.iter().position(|plan| plan.touches(at)))
    }

    pub fn delete(&mut self, selected: Option<Hex>, hovered: Option<Hex>) {
        if let Some(index) = self.target(selected, hovered) { self.discard(index); }
        else { self.orders.pop(); }
    }

    pub fn hovered_index(&self, at: Option<Hex>) -> Option<usize> { self.target(None, at) }

    pub fn reorder(&mut self, at: Option<Hex>, earlier: bool) {
        let Some(index) = self.hovered_index(at) else { return };
        let next = if earlier { index.saturating_sub(1) } else { (index+1).min(self.orders.len()-1) };
        if self.first_dependency(index) != self.first_dependency(next)
            && self.can_swap_placement(index.min(next), index.max(next)) {
            self.orders.swap(index, next);
        }
    }

    pub fn take_action(&mut self, selected: Option<Hex>, hovered: Option<Hex>) -> Option<Execution> {
        let index = [selected, hovered].into_iter().flatten()
            .find_map(|at| self.orders.iter().position(|order| order.ready() && order.touches(at)))
            .or_else(|| self.orders.iter().position(PlannedAction::ready))?;
        let index = self.first_dependency(index);
        if self.orders[index].movement().is_some_and(|plan| self.leader_needed(plan.from)) {
            return None;
        }
        if let PlannedAction::Move(plan) = &mut self.orders[index] && plan.route.turn_ends.len() > 1 {
            let action = plan.action();
            plan.defer_remainder();
            return Some(Execution::single(action));
        }
        Some(self.orders.remove(index).execute())
    }

    pub fn start_batch(&mut self, after: AfterMoves) { self.batch = Some(after); }
    pub fn stop_batch(&mut self) { self.batch = None; }
    pub fn next_batch_action(&mut self) -> Option<Execution> {
        let after = self.batch?;
        if let Some(action) = self.take_action(None, None) { return Some(action); }
        self.stop_batch();
        (after == AfterMoves::EndTurn).then(|| Execution::single(Action::EndTurn))
    }

    pub(super) fn refresh(&mut self, game: &FixedMatch<'_>, legal: &[Action]) {
        let turn = match game.state() {
            MatchState::Playing(turn) if !legal.is_empty() => Some(turn),
            _ => None,
        };
        if turn != self.turn {
            self.change_turn(turn, game, legal);
            return;
        }
        let previous = self.orders.len();
        let mut reserved = 0;
        let mut invalidated = std::collections::HashSet::new();
        for mut order in std::mem::take(&mut self.orders) {
            let valid = !invalidated.contains(&order.origin()) && match self.projected(game, order.origin()) {
                Some(position) => order.refresh_after(game, position),
                None => order.refresh(game, legal),
            };
            if valid {
                if let PlannedAction::Placement(plan) = &mut order {
                    if !plan.affordable(game, reserved) { continue; }
                    reserved += plan.cost;
                }
                self.orders.push(order);
            } else if let PlannedAction::Move(plan) = order {
                invalidated.insert(plan.to);
            }
        }
        if self.orders.len() != previous { self.stop_batch(); }
    }
}

impl Session<'_> {
    fn planned_move(&self, from: Hex, to: Hex) -> Option<PlannedMove> {
        if !self.whiteboard.active { return None; }
        let plan = if let Some(position) = self.whiteboard.projected(&self.game, from) {
            PlannedMove::followup(&self.game, position, from, to)?
        } else {
            PlannedMove::new(&self.game, self.legal_actions(), from, to)?
        };
        if self.whiteboard.placements().any(|order| plan.stops_at(order.to))
            || self.whiteboard.moves().any(|other| other.from != from && plan.conflicts(other)) {
            return None;
        }
        Some(plan)
    }

    pub fn plan_move(&mut self, from: Hex, to: Hex) -> bool {
        let Some(plan) = self.planned_move(from, to) else { return false };
        self.whiteboard.store(PlannedAction::Move(plan));
        true
    }

    pub fn plan_attack(&mut self, choice: AttackChoice, advancement: Option<String>) -> bool {
        if !self.whiteboard.active { return false; }
        let Some(route) = self.hovered_attack() else { return false };
        let Some(preview) = route.weapons.iter().find(|row| row.choice == choice) else { return false };
        let approach = if route.origin == route.staging {
            if !self.legal_actions().contains(&Action::Attack(choice))
                && !self.whiteboard.projected(&self.game, route.origin)
                    .is_some_and(|position| preview.matches_from(&self.game, position.origin())) {
                return false;
            }
            None
        } else {
            let Some(plan) = self.planned_move(route.origin, route.staging) else { return false };
            if plan.first_stop() != route.staging { return false; }
            Some(plan)
        };
        self.whiteboard.store(PlannedAction::Attack { approach, preview: preview.clone(), advancement });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_lite::scenario_bundle::Bundle;

    #[test]
    fn holding_tab_temporarily_inverts_either_mode_once() {
        let mut plans = Whiteboard::default();
        for original in [false, true] {
            plans.active = original;
            plans.invert_while_held(true, true);
            assert_ne!(plans.active, original);
            plans.invert_while_held(true, true);
            plans.invert_while_held(false, true);
            assert_ne!(plans.active, original);
            plans.invert_while_held(false, false);
            assert_eq!(plans.active, original);
        }
    }

    #[test]
    fn planning_moves_stay_on_the_whiteboard_until_executed() {
        let bundle = Bundle::parse(br#"
[terrain_type]
id=flat
string=Gg
[/terrain_type]
[units]
[unit_type]
id=Scout
movement=4
hitpoints=20
[movement_costs]
flat=1
[/movement_costs]
[/unit_type]
[/units]
[scenario]
map_data="Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv
Xv,1 Gg,Gg,Gg,Gg,Gg,2 Gg,Xv
Xv,Gg,Gg,Gg,Gg,Gg,Gg,Xv
Xv,Gg,Gg,Gg,Gg,Gg,Gg,Xv
Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv"
[side]
type=Scout
[unit]
id=scout
type=Scout
x,y=1,3
[/unit]
[/side]
[side]
type=Scout
[/side]
[/scenario]"#).unwrap();
        let mut session = Session::new(bundle.start(7, |_| unreachable!()).unwrap());
        let a = Hex { x:0, y:0 };
        let b = Hex { x:0, y:2 };
        let x = Hex { x:1, y:0 };
        let y = Hex { x:1, y:2 };
        let has_unit = |s: &Session<'_>, at| s.observation().unwrap().units.iter().any(|u| u.position == at);
        assert!(!session.plan_move(a,x));
        session.whiteboard.active = true;
        assert!(session.plan_move(a,x));
        assert!(session.plan_move(b,y));
        assert!(!session.plan_move(b,x));
        assert!(!session.plan_move(a,Hex{x:-1,y:0}));
        assert_eq!(session.whiteboard.orders.len(), 2);
        assert_eq!(session.whiteboard.numbering().collect::<Vec<_>>(), [(1,x), (2,y)]);
        session.whiteboard.reorder(Some(y), true);
        assert_eq!(session.whiteboard.numbering().collect::<Vec<_>>(), [(1,y), (2,x)]);
        assert_eq!(session.whiteboard.orders[0].origin(),b);
        session.whiteboard.reorder(Some(x), true);
        assert_eq!(session.whiteboard.moves().next().unwrap().route.steps.last().unwrap().0, x);
        assert!(has_unit(&session,a) && has_unit(&session,b) && !has_unit(&session,x));
        assert!(session.history().is_empty());
        session.whiteboard.delete(None,Some(x));
        assert_eq!(session.whiteboard.numbering().collect::<Vec<_>>(), [(1,y)]);
        assert_eq!(session.whiteboard.orders[0].origin(),b);
        assert!(session.plan_move(a,x));
        session.whiteboard.active = false;
        let order = session.whiteboard.take_action(None,Some(x)).unwrap().action;
        assert_eq!(order,Action::Move {from:a,to:x});
        session.apply(order).unwrap();
        assert!(has_unit(&session,x) && has_unit(&session,b));
        session.whiteboard.start_batch(AfterMoves::EndTurn);
        let order = session.whiteboard.next_batch_action().unwrap().action;
        assert_eq!(order,Action::Move {from:b,to:y});
        session.apply(order).unwrap();
        assert!(has_unit(&session,y));
        assert_eq!(session.whiteboard.next_batch_action().unwrap().action,Action::EndTurn);
        session.apply(Action::EndTurn).unwrap();
        assert!(session.whiteboard.is_empty() && !session.whiteboard.active);
    }
}
