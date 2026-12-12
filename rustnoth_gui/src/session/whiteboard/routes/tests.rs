use crate::session::{Session, whiteboard::AfterMoves};
use engine_lite::{fixed_match::Action, hex::Hex, scenario_bundle::Bundle};

fn at(x: i32) -> Hex { Hex { x, y: 0 } }

fn lane(first: &str, second: &str) -> Bundle {
    let border = ["Xv"; 14].join(",");
    let mut row = ["Gg"; 14];
    row[0] = "Xv";
    row[1] = "1 Gg";
    row[12] = "2 Gg";
    row[13] = "Xv";
    let row = row.join(",");
    let source = format!(r#"
[terrain_type]
id=flat
string=Gg
[/terrain_type]
[units]
[unit_type]
id=Scout
level=1
movement=3
vision=1
hitpoints=20
[movement_costs]
flat=1
[/movement_costs]
[/unit_type]
[/units]
[scenario]
map_data="{border}
{row}
{border}"
[side]
type=Scout
{first}
[/side]
[side]
type=Scout
{second}
[/side]
[/scenario]"#);
    Bundle::parse(source.as_bytes()).unwrap()
}

#[test]
fn planning_previews_a_single_step_ghost_before_the_destination_is_clicked() {
    let bundle = lane("", "");
    let mut session = Session::new(bundle.start(7, |_| unreachable!()).unwrap());
    let endpoints = Some((at(0), at(1)));
    session.track_pointer(endpoints, false);
    assert!(session.hovered_move().is_some());
    assert_eq!(session.whiteboard.ghost_routes(session.hovered_move()).count(), 0);

    session.whiteboard.active = true;
    session.track_pointer(endpoints, false);
    let destinations: Vec<_> = session.whiteboard.ghost_routes(session.hovered_move())
        .flat_map(|route| route.legs()).map(|leg| leg.last().unwrap().0).collect();
    assert_eq!(destinations, [at(1)]);
    assert!(session.whiteboard.is_empty());
    assert!(session.plan_move(at(0), at(1)));
    session.whiteboard.active = false;
    assert_eq!(session.whiteboard.ghost_routes(session.hovered_move()).count(), 1);
}

#[test]
fn only_the_current_leg_is_executable_and_the_owner_recovers_the_route_next_turn() {
    let bundle = lane("", "");
    let mut session = Session::new(bundle.start(7, |_| unreachable!()).unwrap());
    let endpoints = Some((at(0), at(8)));
    session.track_pointer(endpoints, false);
    assert!(session.hovered_move().is_none());
    session.whiteboard.active = true;
    session.track_pointer(endpoints, false);
    let preview = session.hovered_move().unwrap();
    assert_eq!(preview.turn_ends, [3, 6, 8]);
    let arrows: Vec<_> = preview.legs().map(|leg| (leg[0].0, leg.last().unwrap().0)).collect();
    assert_eq!(arrows, [(at(0), at(3)), (at(3), at(6)), (at(6), at(8))]);
    assert!(session.plan_move(at(0), at(8)));
    assert!(!session.whiteboard.can_place_at(at(3)));
    assert!(!session.whiteboard.can_place_at(at(6)));
    assert!(session.whiteboard.can_place_at(at(4)));
    assert!(session.history().is_empty());
    assert!(!session.legal_actions().contains(&Action::Move { from: at(0), to: at(8) }));
    assert_eq!(session.whiteboard.hovered_index(Some(at(6))), Some(0));

    let first = session.whiteboard.take_action(None, Some(at(6))).unwrap().action;
    assert_eq!(first, Action::Move { from: at(0), to: at(3) });
    session.apply(first).unwrap();
    assert!(!session.whiteboard.has_ready());
    assert!(session.whiteboard.take_action(None, None).is_none());
    assert_eq!(session.whiteboard.moves().next().unwrap().route.turn_ends, [0, 3, 5]);
    session.apply(Action::EndTurn).unwrap();
    assert!(session.whiteboard.is_empty());
    assert!(!session.whiteboard.active);
    assert!(session.whiteboard.hovered_index(Some(at(8))).is_none());

    session.apply(Action::EndTurn).unwrap();
    assert!(session.whiteboard.has_ready());
    session.whiteboard.start_batch(AfterMoves::EndTurn);
    let second = session.whiteboard.next_batch_action().unwrap().action;
    assert_eq!(second, Action::Move { from: at(3), to: at(6) });
    session.apply(second).unwrap();
    let end = session.whiteboard.next_batch_action().unwrap().action;
    assert_eq!(end, Action::EndTurn);
    session.apply(end).unwrap();
    assert!(session.whiteboard.is_empty());
    session.apply(Action::EndTurn).unwrap();
    let last = session.whiteboard.take_action(None, None).unwrap().action;
    assert_eq!(last, Action::Move { from: at(6), to: at(8) });
    session.apply(last).unwrap();
    assert!(session.whiteboard.is_empty());
}

#[test]
fn an_opponent_occupying_the_destination_cancels_the_next_leg() {
    let bundle = lane("", "");
    let mut session = Session::new(bundle.start(7, |_| unreachable!()).unwrap());
    session.whiteboard.active = true;
    assert!(session.plan_move(at(0), at(8)));
    let first = session.whiteboard.take_action(None, None).unwrap().action;
    session.apply(first).unwrap();
    session.apply(Action::EndTurn).unwrap();
    session.apply(Action::Move { from: at(11), to: at(8) }).unwrap();
    session.apply(Action::EndTurn).unwrap();
    assert!(session.whiteboard.is_empty());
    assert!(session.whiteboard.take_action(None, None).is_none());
}

#[test]
fn planning_crosses_friends_without_stopping_on_them_and_can_wait_after_moving() {
    let bundle = lane("[unit]\ntype=Scout\nx,y=4,1\n[/unit]", "");
    let mut session = Session::new(bundle.start(7, |_| unreachable!()).unwrap());
    session.whiteboard.active = true;
    assert!(session.plan_move(at(0), at(8)));
    assert_eq!(session.whiteboard.moves().next().unwrap().route.turn_ends, [2, 5, 8]);
    session.whiteboard.delete(None, Some(at(5)));
    assert!(session.whiteboard.is_empty());
    session.apply(Action::Move { from: at(3), to: at(6) }).unwrap();
    assert!(session.plan_move(at(6), at(9)));
    assert!(!session.whiteboard.has_ready());
    assert_eq!(session.whiteboard.moves().next().unwrap().route.turn_ends, [0, 3]);
    assert!(session.plan_move(at(0), at(2)));
    session.whiteboard.start_batch(AfterMoves::Stop);
    let current = session.whiteboard.next_batch_action().unwrap().action;
    assert_eq!(current, Action::Move { from: at(0), to: at(2) });
    session.apply(current).unwrap();
    assert!(session.whiteboard.next_batch_action().is_none());
    session.whiteboard.delete(None, Some(at(9)));
    assert!(session.whiteboard.is_empty());
}

#[test]
fn a_hidden_enemy_changes_neither_the_path_nor_its_turns_and_shroud_blocks_planning() {
    let clear = lane("fog=yes", "");
    let fog = lane("fog=yes", "[unit]\ntype=Scout\nx,y=8,1\n[/unit]");
    let shroud = lane("shroud=yes", "");
    let preview = |bundle: &Bundle| {
        let game = bundle.start(7, |_| unreachable!()).unwrap();
        game.planning_preview(at(0), at(8))
    };
    let route = preview(&clear).unwrap();
    assert_eq!(route.turn_ends, [3, 6, 8]);
    assert_eq!(preview(&fog), Some(route));
    assert_eq!(preview(&shroud), None);
}

#[test]
fn seeing_a_blocker_mid_leg_discards_the_tail_and_stops_batch_execution() {
    let bundle = lane("fog=yes", "[unit]\ntype=Scout\nx,y=4,1\n[/unit]");
    let mut session = Session::new(bundle.start(7, |_| unreachable!()).unwrap());
    session.whiteboard.active = true;
    assert!(session.plan_move(at(0), at(8)));
    session.whiteboard.start_batch(AfterMoves::EndTurn);
    let first = session.whiteboard.next_batch_action().unwrap().action;
    assert_eq!(first, Action::Move { from: at(0), to: at(3) });
    let mut trace = Vec::new();
    session.apply_recording_walk(first, None, Some(&mut trace)).unwrap();
    assert_eq!(trace.last(), Some(&at(1)));
    assert!(session.whiteboard.is_empty());
    assert!(session.whiteboard.next_batch_action().is_none());
}
