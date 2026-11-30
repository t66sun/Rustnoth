//! The label recorder is independent of move undo, as labels do not change the match.
use super::{Label, Labels, Node, set};
use rustnoth_gui::save_replay::invalid;
use std::{collections::VecDeque, io};

pub(crate) struct TimedEdit {
    pub(crate) after: usize,
    edit: Edit,
}

pub(super) enum Edit {
    Place(Node),
    Clear(usize),
    // Pre-recorder saves contain only the final set of labels.
    Snapshot(Node),
}

impl Labels {
    pub(super) fn record(&mut self, after: usize, edit: Edit) {
        self.modified = true;
        self.timeline.push(TimedEdit { after, edit });
    }

    pub fn rewind_steps(&mut self, after: usize) {
        for change in self.timeline.iter_mut().rev().take_while(|e| e.after > after) {
            change.after = after;
        }
    }

    pub fn checkpoint(&self) -> Option<Node> {
        if !self.modified { return None; }
        let mut saved = self.entries_config();
        let mut timeline = Node::default();
        for change in &self.timeline {
            let (kind, mut cfg) = match &change.edit {
                Edit::Place(label) => ("place", label.clone()),
                Edit::Clear(side) => {
                    let mut cfg = Node::default();
                    set(&mut cfg, "side", side);
                    ("clear", cfg)
                }
                Edit::Snapshot(entries) => ("snapshot", entries.clone()),
            };
            set(&mut cfg, "after", change.after);
            timeline.children.push((kind.into(), cfg));
        }
        saved.children.push(("label_replay".into(), timeline));
        Some(saved)
    }

    pub fn restore(&mut self, saved: &Node, steps: usize) -> io::Result<()> {
        self.read_entries(saved);
        self.timeline.clear();
        self.modified = true;
        let Some(timeline) = saved.children.iter().find(|(tag,_)| tag == "label_replay").map(|(_,n)| n) else {
            self.record(steps, Edit::Snapshot(saved.clone()));
            return Ok(());
        };
        for (tag, cfg) in &timeline.children {
            let after = cfg.attribute("after").and_then(|n| n.parse().ok())
                .filter(|n| *n <= steps && self.timeline.last().is_none_or(|e| e.after <= *n))
                .ok_or_else(|| invalid("Invalid label replay position"))?;
            let mut cfg = cfg.clone();
            cfg.attributes.remove("after");
            let edit = match tag.as_str() {
                "place" if Label::read(&cfg).is_some() => Edit::Place(cfg),
                "snapshot" => Edit::Snapshot(cfg),
                "clear" => Edit::Clear(cfg.attribute("side").and_then(|v| v.parse().ok())
                    .ok_or_else(|| invalid("Missing label owner"))?),
                _ => return Err(invalid("Unknown label replay edit")),
            };
            self.record(after, edit);
        }
        Ok(())
    }

    // A turn replay begins with the checkpoint's labels already on screen.
    pub fn continue_replay_from(&mut self, mut live: Self) {
        live.replay_skip = self.timeline.len();
        *self = live;
    }

    pub fn begin_playback(&mut self) -> VecDeque<TimedEdit> {
        let initial = std::mem::take(&mut self.opening);
        self.read_entries(&initial);
        self.opening = initial;
        let mut changes: VecDeque<_> = std::mem::take(&mut self.timeline).into();
        for edit in changes.drain(..self.replay_skip.min(changes.len())) {
            self.play_edit(edit);
        }
        self.replay_skip = 0;
        changes
    }

    pub fn play_due_edit(&mut self, pending: &mut VecDeque<TimedEdit>, steps: usize) -> bool {
        if pending.front().is_none_or(|change| change.after > steps) { return false; }
        self.play_edit(pending.pop_front().unwrap());
        true
    }

    fn play_edit(&mut self, change: TimedEdit) {
        match &change.edit {
            Edit::Place(config) => {
                let label = Label::read(config).expect("validated label command");
                if label.text.is_empty() {
                    if let Some(group) = self.entries.get_mut(&label.at) {
                        group.remove(label.team());
                        if group.is_empty() { self.entries.remove(&label.at); }
                    }
                } else {
                    self.entries.entry(label.at).or_default().insert(label.team().into(), label);
                }
            }
            Edit::Clear(side) => self.clear_entries(*side),
            Edit::Snapshot(config) => self.read_entries(config),
        }
        self.record(change.after, change.edit);
    }
}
