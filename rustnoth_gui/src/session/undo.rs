use super::{Action, Hex, Session};
use crate::save_replay::Event;
use std::error::Error;

#[derive(Default)]
pub(super) struct Redo {
    at: usize,
    moves: Vec<Event>,
}

impl<'rules> Session<'rules> {
    pub fn can_undo_move(&self) -> bool {
        self.dialogue().is_none() && self.game.last_move_reversible()
            && matches!(self.history.last(), Some(Event::Player(Action::Move { .. }, _, _)))
    }

    pub fn redo_moves(&self) -> &[Event] {
        if self.redo.at == self.history.len() { &self.redo.moves } else { &[] }
    }

    pub fn restore_redo(&mut self, moves: Vec<Event>) {
        self.redo = Redo { at: self.history.len(), moves };
    }

    pub fn undo_move(&mut self, restart: impl FnOnce() -> Result<Self, Box<dyn Error>>)
        -> Result<Option<Hex>, Box<dyn Error>> {
        if !self.can_undo_move() { return Ok(None); }
        let Some((movement @ Event::Player(Action::Move { from, .. }, _, _), prefix)) = self.history.split_last() else { return Ok(None) };
        // Reconstruct from the same scenario opening as a checkpoint. This restores the
        // unit, captured village, queued sight and command history as one operation.
        let mut restored = restart()?;
        for event in prefix { event.apply(&mut restored)?; }
        let mut redo = self.redo_moves().to_vec();
        redo.push(movement.clone());
        restored.restore_redo(redo);
        restored.live_command_seed = self.live_command_seed;
        restored.seed_moves_and_recruits = self.seed_moves_and_recruits;
        restored.animate_combat = self.animate_combat;
        let from = *from;
        *self = restored;
        Ok(Some(from))
    }

    pub fn redo_move(&mut self) -> Result<Option<Hex>, Box<dyn Error>> {
        let Some((event @ Event::Player(Action::Move { to, .. }, _, _), rest)) = self.redo_moves().split_last() else { return Ok(None) };
        let (event, to, rest) = (event.clone(), *to, rest.to_vec());
        event.apply(self)?;
        self.restore_redo(rest);
        Ok(Some(to))
    }
}
