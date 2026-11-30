//! Unexecuted movement orders belong to the local player for the current turn.
use super::Session;
use engine_lite::{fixed_match::{Action, FixedMatch, MatchState, move_preview::{MovePreview, PlannedMover}}, hex::Hex, turn::Turn};

pub struct PlannedMove {
    mover: PlannedMover,
    pub from: Hex,
    pub to: Hex,
    pub route: MovePreview,
}

impl PlannedMove {
    fn action(&self) -> Action { Action::Move { from: self.from, to: self.to } }
    fn touches(&self, at: Hex) -> bool { self.from == at || self.to == at }
}

#[derive(Default)]
pub struct Whiteboard {
    pub active: bool,
    moves: Vec<PlannedMove>,
    turn: Option<Turn>,
    batch: Option<AfterMoves>,
}

#[derive(Clone,Copy, PartialEq, Eq)]
pub enum AfterMoves { Stop, EndTurn }

impl Whiteboard {
    pub fn moves(&self) -> &[PlannedMove] { &self.moves }

    fn target(&self, selected: Option<Hex>, hovered: Option<Hex>) -> Option<usize> {
        [selected, hovered].into_iter().flatten()
            .find_map(|at| self.moves.iter().position(|plan| plan.touches(at)))
    }

    pub fn delete(&mut self, selected: Option<Hex>, hovered: Option<Hex>) {
        if let Some(index) = self.target(selected, hovered) { self.moves.remove(index); }
        else { self.moves.pop(); }
    }

    pub fn hovered_index(&self, at: Option<Hex>) -> Option<usize> { self.target(None, at) }

    pub fn reorder(&mut self, at: Option<Hex>, earlier: bool) {
        let Some(index) = self.hovered_index(at) else { return };
        let next = if earlier { index.saturating_sub(1) } else { (index+1).min(self.moves.len()-1) };
        self.moves.swap(index, next);
    }

    pub fn take_move(&mut self, selected: Option<Hex>, hovered: Option<Hex>) -> Option<Action> {
        if self.moves.is_empty() { return None; }
        let index = self.target(selected, hovered).unwrap_or(0);
        Some(self.moves.remove(index).action())
    }

    pub fn start_batch(&mut self, after: AfterMoves) { self.batch = Some(after); }
    pub fn stop_batch(&mut self) { self.batch = None; }
    pub fn next_batch_action(&mut self) -> Option<Action> {
        let after = self.batch?;
        if let Some(action) = self.take_move(None, None) { return Some(action); }
        self.stop_batch();
        (after == AfterMoves::EndTurn).then_some(Action::EndTurn)
    }

    pub(super) fn refresh(&mut self, game: &FixedMatch<'_>, legal: &[Action]) {
        let turn = match game.state() {
            MatchState::Playing(turn) if !legal.is_empty() => Some(turn),
            _ => None,
        };
        if turn != self.turn {
            *self = Self { turn, ..Self::default() };
            return;
        }
        let previous = self.moves.len();
        self.moves.retain_mut(|plan| {
            if !legal.contains(&plan.action()) || game.planned_mover(plan.from).as_ref() != Some(&plan.mover) { return false; }
            let Some(route) = game.move_preview(plan.from, plan.to) else { return false };
            plan.route = route;
            true
        });
        if self.moves.len() != previous { self.stop_batch(); }
    }
}

impl Session<'_> {
    pub fn plan_move(&mut self, from: Hex, to: Hex) -> bool {
        if !self.whiteboard.active || !self.legal_actions().contains(&Action::Move { from, to })
            || self.whiteboard.moves.iter().any(|other| other.from != from && other.to == to) {
            return false;
        }
        let Some(route) = self.game.move_preview(from, to) else { return false };
        let Some(mover) = self.game.planned_mover(from) else { return false };
        let plan = PlannedMove { mover, from, to, route };
        if let Some(existing) = self.whiteboard.moves.iter_mut().find(|order| order.from == from) {
            *existing = plan;
        } else { self.whiteboard.moves.push(plan); }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_lite::scenario_bundle::Bundle;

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
        assert_eq!(session.whiteboard.moves.len(), 2);
        session.whiteboard.reorder(Some(y), true);
        assert_eq!(session.whiteboard.moves[0].from,b);
        session.whiteboard.reorder(Some(x), true);
        assert_eq!(session.whiteboard.moves[0].route.steps.last().unwrap().0, x);
        assert!(has_unit(&session,a) && has_unit(&session,b) && !has_unit(&session,x));
        assert!(session.history().is_empty());
        session.whiteboard.delete(None,Some(x));
        assert_eq!(session.whiteboard.moves[0].from,b);
        assert!(session.plan_move(a,x));
        session.whiteboard.active = false;
        let order = session.whiteboard.take_move(None,Some(x)).unwrap();
        assert_eq!(order,Action::Move {from:a,to:x});
        session.apply(order).unwrap();
        assert!(has_unit(&session,x) && has_unit(&session,b));
        session.whiteboard.start_batch(AfterMoves::EndTurn);
        let order = session.whiteboard.next_batch_action().unwrap();
        assert_eq!(order,Action::Move {from:b,to:y});
        session.apply(order).unwrap();
        assert!(has_unit(&session,y));
        assert_eq!(session.whiteboard.next_batch_action(),Some(Action::EndTurn));
        session.apply(Action::EndTurn).unwrap();
        assert!(session.whiteboard.moves.is_empty() && !session.whiteboard.active);
    }
}
