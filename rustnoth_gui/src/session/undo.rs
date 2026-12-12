use super::{Hex, Session};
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
            && self.history.last().and_then(Event::movement).is_some()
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
        let Some((movement, prefix)) = self.history.split_last() else { return Ok(None) };
        let Some((from, _)) = movement.movement() else { return Ok(None) };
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
        *self = restored;
        Ok(Some(from))
    }

    pub fn redo_move(&mut self) -> Result<Option<Hex>, Box<dyn Error>> {
        let Some((event, rest)) = self.redo_moves().split_last() else { return Ok(None) };
        let Some((_, to)) = event.movement() else { return Ok(None) };
        let (event, rest) = (event.clone(), rest.to_vec());
        event.apply(self)?;
        self.restore_redo(rest);
        Ok(Some(to))
    }
}
