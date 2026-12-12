use super::{Action, FixedMatch, MatchError, MatchState};
use crate::{hex::Hex, visibility::HexVisibility};

/// A normal click can set a continuation. A whiteboard stop belongs to its plan,
/// and a continuation keeps walking past further sightings on this route.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveOrder {
    Planned,
    Continue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InterruptedMove {
    pub destination: Hex,
    pub enemies: u64,
    pub friends: u64,
}

pub struct VisibleWalk {
    pub side: usize,
    pub unit_type: String,
    /// Each pair is a visible edge. Hidden gaps have no elapsed time or coordinates.
    pub edges: Vec<(Hex, Hex)>,
    pub visible_destination: Option<Hex>,
}

pub(super) enum Trace<'a> {
    Own(&'a mut Vec<Hex>, Option<MoveOrder>),
    Observer(usize, &'a mut Option<VisibleWalk>),
}

impl FixedMatch<'_> {
    /// Only the current side can resume its own unit's interrupted order.
    pub fn interrupted_move(&self, from: Hex) -> Option<InterruptedMove> {
        let MatchState::Playing(turn) = self.state else { return None };
        let unit = self.scenario.board.unit_at(from)?;
        if unit.side != turn.side || unit.moves_left <= 0 { return None; }
        let &(stopped_at, order) = self.interrupted_moves.get(&unit.serial)?;
        (from == stopped_at).then_some(order)
    }

    pub fn move_with_order(&mut self, from: Hex, to: Hex, order: Option<MoveOrder>, trace: &mut Vec<Hex>)
        -> Result<MatchState, MatchError> {
        trace.clear();
        if order == Some(MoveOrder::Continue) && self.interrupted_move(from).map(|m| m.destination) != Some(to) {
            return Err(MatchError::ActionUnavailable);
        }
        self.step_with_choices(Action::Move { from, to }, None, None, None, Some(Trace::Own(trace, order)))
    }

    pub fn move_for_viewer(&mut self, from: Hex, to: Hex, viewer: usize, walk: &mut Option<VisibleWalk>)
        -> Result<MatchState, MatchError> {
        if !(1..=self.scenario.sides.len()).contains(&viewer) { return Err(MatchError::ActionUnavailable); }
        *walk = None;
        self.step_with_choices(Action::Move { from, to }, None, None, None, Some(Trace::Observer(viewer, walk)))
    }

    pub(super) fn walk(&mut self, side: usize, from: Hex, to: Hex, trace: Option<Trace<'_>>) -> Result<bool, MatchError> {
        let route = self.planned_route(side, from, to)?;
        let (mut position, mut moves_left) = route[0];
        let mut landed_index = 0;
        let mut facing = None;
        let mut discovered = Vec::new();
        let board = &self.scenario.board;
        let sides = &self.scenario.sides;
        let moving_side = &sides[side - 1];
        let mover = board.unit_at(from).expect("validated route origin");
        let mover_serial = mover.serial;
        let uses_vision = moving_side.fog || moving_side.shroud;
        let delayed = uses_vision && !moving_side.auto_shroud;
        let mut view = (uses_vision && !delayed).then(|| self.effective_vision(side));
        let order = match &trace { Some(Trace::Own(_, order)) => *order, _ => None };
        let mut sightings = InterruptedMove { destination: to, enemies: 0, friends: 0 };
        let mut sighted_stop = false;
        let mut revealed_terrain = false;

        // Native movement checks the plotted path for hidden units before moving the scout.
        // An allied occupant can be traversed but cannot become the scout's final location.
        for (index, steps) in route.windows(2).enumerate() {
            let (previous, _) = steps[0];
            let (next, remaining) = steps[1];
            // A hidden occupant blocks a tunnel without revealing the remote exit.
            if previous.distance(next) > 1 && (board.unit_at(next).is_some() || previous != position) {
                break;
            }
            match board.unit_at(next) {
                Some(occupant) if sides[side - 1].is_enemy(&sides[occupant.side - 1]) => {
                    discovered.push(next);
                    break;
                }
                None => {
                    position = next;
                    landed_index = index + 1;
                    facing = previous.direction_to_neighbor(next).or(facing);
                }
                Some(_) => {}
            }
            moves_left = remaining;
            discovered.extend(next.neighbors().filter(|&neighbor| {
                board.unit_at(neighbor).is_some()
                    && !self.unit_visible_on_known_hex(side, neighbor)
            }));
            if let Some(view) = &mut view {
                let sight = self.unit_sight(from, next, mover);
                revealed_terrain |= sight.iter().any(|&at| view.visibility(at) != HexVisibility::Visible);
                for &hex in &sight {
                    if view.at(hex) == Some(HexVisibility::Visible) { continue; }
                    let Some(other) = board.unit_at(hex).filter(|u| u.side != side) else { continue };
                    if !self.unit_visible_on_known_hex(side, hex) { continue; }
                    if moving_side.is_enemy(&sides[other.side - 1]) { sightings.enemies += 1; }
                    else { sightings.friends += 1; }
                }
                self.vision[side - 1].add_sight(sight.iter().copied());
                view.add_sight(sight);
            }
            if !discovered.is_empty() {
                moves_left = 0;
                break;
            }
            if order != Some(MoveOrder::Continue) && position == next && (sightings.enemies > 0 || sightings.friends > 0) {
                let code = board.map().terrain_at(next).expect("route stays on the map");
                if !self.rules.terrain.features(code).village || self.village_owners.get(&next) == Some(&side) {
                    sighted_stop = position != to;
                    break;
                }
            }
        }

        let travelled = &route[..=landed_index];
        if delayed {
            for &(hex, _) in travelled {
                let sight = self.unit_sight(from, hex, mover);
                self.deferred_sight.extend(sight);
            }
            // A blocked or ambushed move commits the route and uncovers the blocker.
            if !discovered.is_empty() {
                self.vision[side - 1].add_sight(std::mem::take(&mut self.deferred_sight));
            }
        }
        let visible_edges = if let Some(Trace::Observer(viewer, _)) = &trace {
            let vision = self.effective_vision(*viewer);
            let visible = |hex| {
                vision.at(hex) == Some(HexVisibility::Visible) && if hex == from {
                    self.unit_visible_on_known_hex(*viewer, hex)
                } else {
                    board.unit_visible_at(*viewer, hex, mover, false, self.lawful_bonus_at(self.current_round, hex),
                        |a,b| sides[a - 1].is_enemy(&sides[b - 1]))
                }
            };
            travelled.windows(2).map(|pair| (pair[0].0, pair[1].0))
                .filter(|&(a,b)| visible(a) && visible(b)).collect()
        } else { Vec::new() };
        let board = &mut self.scenario.board;
        let reversible = position == to && !revealed_terrain && discovered.is_empty();
        self.interrupted_moves.remove(&mover_serial);
        board.finish_walk(from, position, moves_left, facing);
        for hex in discovered {
            board.uncover_unit(hex);
        }
        let captured = self.capture_village(side, position)?;
        if self.scenario.board.unit_at(position).is_none_or(|unit| unit.serial != mover_serial) { return Ok(false); }
        if captured {
            self.scenario.board.stop_movement(position);
        }
        if position != from {
            self.fire_unit_event("moveto", position)?;
        }
        if let Some(unit) = self.scenario.board.unit_at(position).filter(|u| u.serial == mover_serial && u.side == side) {
            if sighted_stop && order.is_none() && unit.moves_left > 0 {
                self.interrupted_moves.insert(mover_serial, (position, sightings));
            }
            match trace {
                Some(Trace::Own(out, _)) => out.extend(travelled.iter().map(|&(hex, _)| hex)),
                Some(Trace::Observer(viewer, out)) if !visible_edges.is_empty() => {
                    let destination_seen = self.effective_vision(viewer).at(position) == Some(HexVisibility::Visible)
                        && self.unit_visible_on_known_hex(viewer, position);
                    *out = Some(VisibleWalk { side, unit_type: unit.unit_type.id.clone(), edges: visible_edges,
                        visible_destination: destination_seen.then_some(position) });
                }
                _ => {}
            }
        }
        Ok(reversible)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{fixed_match::Action, scenario_bundle::Bundle};

    const START: Hex = Hex { x: 0, y: 0 };
    const STOP: Hex = Hex { x: 3, y: 0 };
    const GOAL: Hex = Hex { x: 6, y: 0 };

    fn scenario(fog: bool, forest: bool, scout_row: &str) -> Bundle {
        scenario_with_events(fog, forest, scout_row, "")
    }

    fn scenario_with_events(fog: bool, forest: bool, scout_row: &str, events: &str) -> Bundle {
        let fog = if fog { "yes" } else { "no" };
        let enemy_row = if forest {
            "Gg,Gg,Gg,Gg,2 Gg^Fp,Gg,Gg,Gg"
        } else {
            "Xv,Xv,Xv,Xv,Xv,Xv,Xv,2 Gg"
        };
        let wml = format!(r#"
[terrain_type]
    id=flat
    string=Gg
[/terrain_type]
[terrain_type]
    id=village
    string=^Vh
    aliasof=_bas
    gives_income=yes
[/terrain_type]
[units]
    [unit_type]
        id=Elvish Scout
        hitpoints=32
        movement=9
        vision=0
        [movement_costs]
            flat=1
        [/movement_costs]
    [/unit_type]
    [unit_type]
        id=Wose
        hitpoints=52
        level=2
        [abilities]
            [hides]
                id=ambush
                [filter]
                    [filter_location]
                        terrain=*^F*,*^Qhhf,*^Qhuf
                    [/filter_location]
                [/filter]
            [/hides]
        [/abilities]
    [/unit_type]
[/units]
[scenario]
    map_data="Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv
Xv,{scout_row},Xv
Xv,{enemy_row},Xv
Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv"
    [side]
        side=1
        team_name=west
        id=scout
        type=Elvish Scout
        fog={fog}
        [unit]
            type=Elvish Scout
            x,y=2,1
        [/unit]
    [/side]
    [side]
        side=2
        team_name=east
        type=Wose
    [/side]
    {events}
[/scenario]
"#);
        Bundle::parse(wml.as_bytes()).unwrap()
    }

    #[test]
    fn observer_plays_only_the_walk_that_resolved_and_skipping_preserves_the_game() {
        let bundle = scenario(false, true, "1 Gg,Gg,Gg,Gg^Vh,Gg,Gg,Gg^Vh,Gg");
        let mut shown = bundle.start(1, |_| unreachable!()).unwrap();
        let mut skipped = bundle.start(1, |_| unreachable!()).unwrap();
        let mut movement = None;
        shown.move_for_viewer(START, GOAL, 2, &mut movement).unwrap();
        assert!(!shown.last_move_reversible(), "an ambush commits the movement");
        skipped.step(Action::Move { from: START, to: GOAL }).unwrap();
        let movement = movement.unwrap();
        let mid1 = Hex { x: 1, y: 0 };
        let mid2 = Hex { x: 2, y: 0 };
        assert_eq!(movement.edges, [(START, mid1), (mid1, mid2), (mid2, STOP)]);
        assert_eq!(movement.visible_destination, Some(STOP));
        assert_eq!(shown.observation_for(1), skipped.observation_for(1));
        assert_eq!(shown.observation_for(2), skipped.observation_for(2));
    }

    #[test]
    fn moveto_fires_on_the_actual_stop_after_an_ambush() {
        let events = r#"
            [event]
                name=moveto
                [filter]
                    x=2,4-5
                    y=2,1
                    side=1
                    id=scout,second_scout
                    type=Cavalryman,Elvish Scout
                [/filter]
                [gold]
                    side=1
                    amount=7
                [/gold]
                [allow_recruit]
                    side=1
                    type=Wose
                [/allow_recruit]
            [/event]
            [event]
                name=moveto
                [filter]
                    x=2-3,7
                    y=1,1
                [/filter]
                [gold]
                    side=1
                    amount=100
                [/gold]
            [/event]
            [event]
                name=moveto
                [filter]
                    x=4
                    race=elf
                [/filter]
                [gold]
                    side=1
                    amount=1000
                [/gold]
            [/event]"#;
        let bundle = scenario_with_events(true, true, "1 Gg,Gg,Gg,Gg^Vh,Gg,Gg,Gg^Vh,Gg", events);
        let mut game = bundle.start(1, |_| unreachable!()).unwrap();
        let initial = game.gold[0];
        game.step(Action::Move { from: START, to: GOAL }).unwrap();
        assert_eq!(game.scenario.board.unit_at(STOP).unwrap().id.as_deref(), Some("scout"));
        assert_eq!(game.gold[0], initial + 7);
        assert!(game.scenario.sides[0].recruits.contains("Wose"));
    }

    #[test]
    fn a_village_capture_rewards_its_unit_before_moveto_and_only_when_ownership_changes() {
        let events = r#"
            [event]
                name=capture
                first_time_only=no
                [filter]
                    side=1
                    x,y=4,1
                    id=scout
                [/filter]
                [gold]
                    side=1
                    amount=9
                [/gold]
                [allow_recruit]
                    side=1
                    type=Wose
                [/allow_recruit]
            [/event]
            [event]
                name=moveto
                [filter]
                    x,y=4,1
                [/filter]
                [disallow_recruit]
                    side=1
                    type=Wose
                [/disallow_recruit]
            [/event]"#;
        let bundle = scenario_with_events(false, false, "1 Gg,Gg,Gg,Gg^Vh,Gg,Gg,Gg,Gg", events);
        let mut game = bundle.start(1, |_| unreachable!()).unwrap();
        game.village_owners.insert(STOP, 2);
        let initial = game.gold[0];
        game.step(Action::Move { from: START, to: STOP }).unwrap();
        assert_eq!(game.gold[0], initial + 9);
        assert_eq!(game.village_owners.get(&STOP), Some(&1));
        assert!(!game.scenario.sides[0].recruits.contains("Wose"));
        game.step(Action::EndTurn).unwrap();
        game.step(Action::EndTurn).unwrap();
        let gold = game.gold[0];
        let next = Hex { x: 4, y: 0 };
        game.step(Action::Move { from: STOP, to: next }).unwrap();
        game.step(Action::Move { from: next, to: STOP }).unwrap();
        assert_eq!(game.gold[0], gold);
        assert!(!game.scenario.sides[0].recruits.contains("Wose"));
    }

    #[test]
    fn a_campaign_destination_can_finish_a_match_with_both_leaders_alive() {
        let events = "[event]\nname=moveto\n[filter]\nx,y=4,1\nid=scout\n[/filter]\n[endlevel]\nresult=victory\n[/endlevel]\n[/event]";
        let bundle = scenario_with_events(false, false, "1 Gg,Gg,Gg,Gg,Gg,Gg,Gg,Gg", events);
        let mut game = bundle.start(1, |_| unreachable!()).unwrap();
        assert_eq!(game.step(Action::Move { from: START, to: STOP }).unwrap(),
                   crate::fixed_match::MatchState::CampaignVictory);
    }

    #[test]
    fn unmatched_arrivals_leave_once_handlers_pending_and_matching_arrivals_can_repeat() {
        let reward = |once: &str, amount: i32| format!(
            "[event]\nname=moveto\nfirst_time_only={once}\n[filter]\nx=4\ny=1\nid=scout\n[/filter]\n\
             [gold]\nside=1\namount={amount}\n[/gold]\n[/event]\n"
        );
        let events = reward("yes", 7) + &reward("no", 2) + &reward("no", 100).replace("x=4", "x=1");
        let bundle = scenario_with_events(false, false, "1 Gg,Gg,Gg,Gg,Gg,Gg,Gg,Gg", &events);
        let mut game = bundle.start(1, |_| unreachable!()).unwrap();
        let initial = game.gold[0];
        assert!(game.step(Action::Move { from: START, to: START }).is_err());
        assert_eq!(game.gold[0], initial);
        let through = Hex { x: 2, y: 0 };
        let away = Hex { x: 4, y: 0 };
        for (from, to, bonus) in [(START, through, 0), (through, STOP, 9), (STOP, away, 9), (away, STOP, 11)] {
            game.step(Action::Move { from, to }).unwrap();
            assert_eq!(game.gold[0], initial + bonus);
            assert_eq!(game.last_move_reversible(), to != STOP);
        }
    }

    #[test]
    fn discovering_a_wose_stops_the_scout_and_reveals_only_the_travelled_route() {
        let enemy = Hex { x: 4, y: 1 };
        for fog in [false, true] {
            let bundle = scenario(fog, true, "1 Gg,Gg,Gg,Gg^Vh,Gg,Gg,Gg^Vh,Gg");
            let mut game = bundle.start(1, |_| unreachable!()).unwrap();
            let action = Action::Move { from: START, to: GOAL };
            let (view, candidates) = game.decision().unwrap();
            assert!(!view.units.iter().any(|unit| unit.position == enemy));
            assert!(candidates.contains(&action));

            let mut trace = Vec::new();
            game.move_with_trace(START, GOAL, &mut trace).unwrap();
            assert_eq!(trace, [START, Hex { x: 1, y: 0 }, Hex { x: 2, y: 0 }, STOP]);
            let scout = game.scenario.board.unit_at(STOP).unwrap();
            assert_eq!((scout.unit_type.id.as_str(), scout.moves_left, scout.attacks_left), ("Elvish Scout", 0, 1));
            assert_eq!(scout.facing, Some(crate::hex::Direction::SouthEast));
            assert!(!game.scenario.board.uncover_unit(enemy));
            assert_eq!(game.village_owners.get(&STOP), Some(&1));
            assert!(!game.village_owners.contains_key(&GOAL));
            let view = game.observation_for(1).unwrap();
            assert!(view.units.iter().any(|unit| unit.position == enemy));
            assert_eq!(view.tiles.iter().find(|tile| tile.position == GOAL).unwrap().visible, !fog);
        }
    }

    #[test]
    fn open_route_crosses_an_ally_and_charges_only_the_six_entered_hexes() {
        let bundle = scenario(false, false, "1 Gg,Gg,Gg,Gg,Gg,Gg,Gg,Gg");
        let mut game = bundle.start(1, |_| unreachable!()).unwrap();
        game.step(Action::Move { from: START, to: GOAL }).unwrap();
        let scout = game.scenario.board.unit_at(GOAL).unwrap();
        assert_eq!(scout.moves_left, 3);
        assert_eq!(scout.facing, Some(crate::hex::Direction::NorthEast));
        assert_eq!(game.scenario.board.unit_at(Hex { x: 1, y: 0 }).unwrap().side, 1);
    }

    #[test]
    fn an_unseen_blocker_is_not_overwritten_or_charged_as_an_entered_hex() {
        let bundle = scenario(true, false, "1 Gg,Gg,Gg,Gg,Gg,Gg,Gg,Gg");
        let mut game = bundle.start(1, |_| unreachable!()).unwrap();
        let blocker = Hex { x: 4, y: 0 };
        // The scout sights the blocker while passing through an ally and has no
        // vacant tile to stop on before attempting to enter the blocker's tile.
        game.scenario.board.place_recruit(1, "Elvish Scout", STOP).unwrap();
        game.scenario.board.place_recruit(2, "Elvish Scout", blocker).unwrap();
        let action = Action::Move { from: START, to: GOAL };
        assert!(game.decision().unwrap().1.contains(&action));
        let route: Vec<_> = game.planned_route(1, START, GOAL).unwrap().into_iter().map(|(hex, _)| hex).collect();
        assert_eq!(route, (0..=6).map(|x| Hex { x, y: 0 }).collect::<Vec<_>>());
        let preview = game.move_preview(START, GOAL).unwrap();
        assert_eq!(preview.steps, route.iter().map(|&hex| (hex, 1)).collect::<Vec<_>>());
        assert!(!preview.zone_of_control && !preview.capture);
        assert!(game.move_preview(blocker, START).is_none());
        game.step(action).unwrap();
        assert_eq!(game.scenario.board.unit_at(Hex { x: 2, y: 0 }).unwrap().moves_left, 6);
        assert_eq!(game.scenario.board.unit_at(blocker).unwrap().side, 2);
        assert!(!game.scenario.board.uncover_unit(blocker));
    }

    fn sighting_lane(third_tile: &str, concealment: &str) -> Bundle {
        let border = ["Xv"; 19].join(",");
        let mut row = ["Gg"; 19];
        row[0] = "Xv";
        row[1] = "1 Gg";
        row[3] = third_tile;
        row[13] = "2 Gg";
        row[18] = "Xv";
        let row = row.join(",");
        let config = format!(r#"
[terrain_type]
    id=flat
    string=Gg
[/terrain_type]
[terrain_type]
    id=village
    string=^Vh
    aliasof=_bas
    gives_income=yes
[/terrain_type]
[units]
    [unit_type]
        id=Scout
        hitpoints=32
        movement=9
        [movement_costs]
            flat=1
        [/movement_costs]
    [/unit_type]
    [unit_type]
        id=Lookout
        hitpoints=33
        {concealment}
    [/unit_type]
[/units]
[scenario]
    map_data="{border}
{row}
{border}"
    [side]
        side=1
        type=Scout
        fog=yes
    [/side]
    [side]
        side=2
        type=Lookout
        fog=yes
    [/side]
[/scenario]"#);
        Bundle::parse(config.as_bytes()).unwrap()
    }

    #[test]
    fn sighting_a_foreign_unit_stops_once_at_the_first_reasonable_hex_with_unspent_moves() {
        let enemy = Hex { x: 12, y: 0 };
        for (tile, stop_x, remaining) in [("Gg", 2, 7), ("Gg^Vh", 3, 6)] {
            let bundle = sighting_lane(tile, "");
            let mut game = bundle.start(1, |_| unreachable!()).unwrap();
            let stop = Hex { x: stop_x, y: 0 };
            assert!(!game.observation_for(1).unwrap().units.iter().any(|u| u.position == enemy));
            game.step(Action::Move { from: START, to: GOAL }).unwrap();
            assert_eq!(game.scenario.board.unit_at(stop).unwrap().moves_left, remaining);
            assert_eq!(game.interrupted_move(stop), Some(InterruptedMove { destination: GOAL, enemies: 1, friends: 0 }));
            assert!(game.observation_for(1).unwrap().units.iter().any(|u| u.position == enemy));
            assert!(game.village_owners.is_empty());
            game.step(Action::Move { from: stop, to: GOAL }).unwrap();
            assert_eq!(game.interrupted_move(GOAL), None);
            assert_eq!(game.scenario.board.unit_at(GOAL).unwrap().moves_left, 3);
        }
    }

    #[test]
    fn only_an_interrupted_order_can_be_continued_and_it_expires_with_the_turn() {
        let bundle = sighting_lane("Gg", "");
        let mut game = bundle.start(1, |_| unreachable!()).unwrap();
        let stop = Hex { x: 2, y: 0 };
        let mut trace = Vec::new();
        assert_eq!(game.move_with_order(START, GOAL, Some(MoveOrder::Continue), &mut trace),
            Err(MatchError::ActionUnavailable));
        game.move_with_trace(START, GOAL, &mut trace).unwrap();
        assert_eq!(trace.last(), Some(&stop));
        assert_eq!(game.move_with_order(stop, STOP, Some(MoveOrder::Continue), &mut trace),
            Err(MatchError::ActionUnavailable));
        assert_eq!(game.interrupted_move(stop).unwrap().destination, GOAL);
        game.step(Action::EndTurn).unwrap();
        assert!(game.interrupted_move(stop).is_none());
        game.step(Action::EndTurn).unwrap();
        assert!(game.interrupted_move(stop).is_none());

        let mut planned = bundle.start(1, |_| unreachable!()).unwrap();
        planned.move_with_order(START, GOAL, Some(MoveOrder::Planned), &mut trace).unwrap();
        assert_eq!(trace.last(), Some(&stop));
        assert!(planned.interrupted_move(stop).is_none());
    }

    #[test]
    fn revealing_the_terrain_of_a_concealed_unit_does_not_interrupt_a_move() {
        let bundle = sighting_lane("Gg", "[abilities]\n[hides]\nid=hidden\n[/hides]\n[/abilities]");
        let mut game = bundle.start(1, |_| unreachable!()).unwrap();
        game.step(Action::Move { from: START, to: GOAL }).unwrap();
        assert_eq!(game.scenario.board.unit_at(GOAL).unwrap().moves_left, 3);
        let view = game.observation_for(1).unwrap();
        let enemy = Hex { x: 12, y: 0 };
        assert!(view.tiles.iter().any(|tile| tile.position == enemy && tile.visible));
        assert!(!view.units.iter().any(|unit| unit.position == enemy));
    }
}
