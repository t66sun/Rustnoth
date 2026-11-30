//! The battlefield turn menus list this scenario's actual automatic saves.
use crate::{LoadedGame, map_menus::Command, saved_game::{self, Slot}};
use engine_lite::{fixed_match::MatchState, turn::Turn, wml::Node};
use rustnoth_gui::{save_replay::Event, session::Session};
use std::{collections::BTreeMap, error::Error, fs, io, path::Path, time::{SystemTime, UNIX_EPOCH}};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(crate) enum Mode { Load, Replay }

pub(crate) fn new_series() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos() << 32 | u128::from(std::process::id())
}

pub(crate) fn playing_turn(session: &Session<'_>) -> Option<Turn> {
    match session.state() {
        MatchState::Playing(turn) if !session.has_computer_action() => Some(turn),
        _ => None,
    }
}

pub(super) struct History {
    series: u128,
    slots: BTreeMap<i32, Slot>,
    limit: usize,
}

impl History {
    pub fn new(series: u128, profile: &Node) -> Self {
        let limit = profile.attribute("auto_save_max").and_then(|v| v.parse().ok()).unwrap_or(10);
        Self { series, slots: BTreeMap::new(), limit }
    }

    pub fn refresh(&mut self, base: &Path) -> io::Result<()> {
        let mut slots = BTreeMap::new();
        for slot in saved_game::slots(base)? {
            if let Some((id, turn)) = auto_id(&slot) && id == self.series {
                slots.entry(turn).or_insert(slot);
            }
        }
        self.slots = slots;
        Ok(())
    }

    pub fn enabled(&self) -> bool { self.limit != 0 }

    pub fn record(&mut self, round: i32, slot: Slot) -> io::Result<()> {
        let base = slot.directory.parent().ok_or(io::ErrorKind::InvalidInput)?.to_owned();
        // Publish the new complete save before removing the previous copy.
        if let Some(old) = self.slots.insert(round, slot) { remove_slot(old)?; }
        // Wesnoth applies the automatic-save limit across the whole profile.
        if round > 0 && self.limit < 61 {
            let autos = saved_game::slots(&base)?.into_iter().filter_map(|slot| {
                let (_, turn) = auto_id(&slot)?;
                (turn > 0).then_some((turn, slot))
            });
            for (turn, old) in autos.skip(self.limit) {
                if self.slots.get(&turn).is_some_and(|s| s.directory == old.directory) { self.slots.remove(&turn); }
                remove_slot(old)?;
            }
        }
        Ok(())
    }

    pub fn commands(&self, current: i32, out: &mut Vec<Command>) {
        let turns = self.slots.range(..=current).rev().map(|(&round, _)| round);
        let count = turns.clone().count();
        for (index, round) in turns.enumerate() {
            // 1.18.8 append_items keeps the two most recent, thirds, and oldest.
            if count <= 5 || [0, 1, count/3, count*2/3, count-1].contains(&index) {
                out.extend([Command::GoTurn(Mode::Load,round), Command::GoTurn(Mode::Replay,round)]);
            }
        }
    }

    pub fn load(&self, round: i32, mode: Mode, history: &[Event], root: &Path) -> Result<LoadedGame, Box<dyn Error>> {
        let slot = self.slots.get(&round).ok_or("Turn save not found")?;
        let (mut data, players) = saved_game::load(slot, root)?;
        if data.turn_series != self.series { return Err("The file you have tried to load is not from the current session.".into()); }
        if mode == Mode::Replay {
            let restore = data.restore.as_mut().ok_or("Missing turn snapshot")?;
            let suffix = history.strip_prefix(restore.events.as_slice())
                .ok_or("The file you have tried to load is not from the current session.")?;
            restore.turn_replay = Some(suffix.to_vec());
        }
        Ok((Box::new(data), players))
    }
}

fn remove_slot(slot: Slot) -> io::Result<()> {
    match fs::remove_dir_all(slot.directory) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

fn auto_id(slot: &Slot) -> Option<(u128, i32)> {
    let (stamp_pid, marker) = slot.directory.file_stem()?.to_str()?.split_once("-auto-")?;
    let (stamp, pid) = stamp_pid.split_once('-')?;
    stamp.parse::<u128>().ok()?;
    pid.parse::<u32>().ok()?;
    let (series, turn) = marker.split_once('-')?;
    Some((series.parse().ok()?, turn.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BoardData;
    use engine_lite::fixed_match::Action;
    use rustnoth_gui::session::Players;

    #[test]
    fn turn_saves_reopen_their_round_and_replay_only_the_current_history_suffix() {
        let root=std::env::temp_dir().join(format!("rustnoth-turns-{}",new_series()));
        fs::create_dir_all(root.join("data/core/images")).unwrap();
        let board=BoardData::from_source(b"[scenario]\nid=turn-menu\nmap_data=\"Xv,Xv,Xv,Xv\nXv,1 Gg,2 Gg,Xv\nXv,Xv,Xv,Xv\"\n[side]\ntype=Guard\nteam_name=one\n[/side]\n[side]\ntype=Guard\nteam_name=two\n[/side]\n[/scenario]",
            b"[units]\n[unit_type]\nid=Guard\nhitpoints=20\n[/unit_type]\n[/units]",
            root.clone(),root.clone(),27).unwrap();
        let base=root.join("saves");
        let profile=Node::default();
        let mut live=History::new(board.turn_series,&profile);
        let mut session=Session::with_players(board.scenario.start(27, |_| unreachable!()).unwrap(), Players::HotSeat);
        for round in 1..=9 {
            assert_eq!(playing_turn(&session).unwrap(),Turn { round, side: 1 });
            let slot=saved_game::write_slot(&base,"Turn",&board,Players::HotSeat,None,session.history(),session.redo_moves(),None,None,None,Some(round)).unwrap();
            live.record(round,slot).unwrap();
            session.apply(Action::EndTurn).unwrap();
            session.apply(Action::EndTurn).unwrap();
        }
        let events=session.history();
        let mut reopened=History::new(board.turn_series,&profile);
        reopened.refresh(&base).unwrap();
        let mut commands=Vec::new();
        reopened.commands(8,&mut commands);
        assert_eq!(commands.iter().filter_map(|c| if let Command::GoTurn(Mode::Load,n)=c {Some(*n)} else {None}).collect::<Vec<_>>(), [8,7,6,3,1]);
        let loaded=reopened.load(3,Mode::Load,events,&root).unwrap().0.restore.unwrap();
        assert_eq!(loaded.events,&events[..4]);
        assert!(loaded.turn_replay.is_none());
        let mut snapshot=reopened.load(3,Mode::Replay,events,&root).unwrap().0;
        let replay=snapshot.restore.take().unwrap();
        let mut playback=Session::new(snapshot.scenario.start(snapshot.seed, |_| unreachable!()).unwrap());
        for event in replay.events { event.apply(&mut playback).unwrap(); }
        assert_eq!(playing_turn(&playback).unwrap(),Turn { round: 3, side: 1 });
        for event in replay.turn_replay.unwrap() { event.apply(&mut playback).unwrap(); }
        assert_eq!(playing_turn(&playback),playing_turn(&session));
        assert_eq!(playback.observation(),session.observation());
        assert!(reopened.load(3,Mode::Replay,&events[..2],&root).is_err());
        let mut other=History::new(new_series(),&profile);
        other.refresh(&base).unwrap();
        assert!(other.slots.is_empty());
        saved_game::save(&base, "Keep this manual slot", &board, Players::HotSeat, None, events, None, None, None).unwrap();
        reopened.limit = 2;
        for turn in [0, 10] {
            let slot = saved_game::write_slot(&base, "Checkpoint", &board, Players::HotSeat, None,
                events, &[], None, None, None, Some(turn)).unwrap();
            reopened.record(turn, slot).unwrap();
        }
        reopened.refresh(&base).unwrap();
        assert_eq!(reopened.slots.keys().copied().collect::<Vec<_>>(), [0, 9, 10]);
        assert!(saved_game::slots(&base).unwrap().iter().any(|s| s.label == "Keep this manual slot"));
        fs::remove_dir_all(root).unwrap();
    }
}
