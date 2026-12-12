use super::Session;
use engine_lite::{fixed_match::{Action, MatchError}, hex::Hex, scenario_bundle::Bundle};

const REVOLT: &str = "peasant_revolt_menu_option";

#[test]
fn debug_create_places_a_ready_unit_without_spending_gold_or_counting_a_recruit() {
    use engine_lite::fixed_match::DebugUnit;
    let map = format!("{MAP}[/scenario]").replace("fog=yes", "fog=no");
    let bundle = Bundle::parse(map.as_bytes()).unwrap();
    let start = || Session::new(bundle.start(3, |_| unreachable!()).unwrap());
    let mut live = start();
    let at = Hex { x: 1, y: 0 };
    let unit = DebugUnit { type_id: "Peasant".into(), female: false, variation: String::new() };
    assert!(live.debug_create(at, &unit).unwrap());
    let view = live.observation().unwrap();
    assert_eq!(view.gold, Some(100));
    let created = view.units.iter().find(|u| u.position == at).unwrap();
    assert_eq!((created.side, created.moves_left), (1, Some(5)));
    assert!(live.statistics().unwrap().recruits.kinds.is_empty());
    let mut loaded = start();
    crate::save_replay::Event::decode(&live.history()[0].encode()).unwrap().apply(&mut loaded).unwrap();
    assert_eq!(live.observation(), loaded.observation());
}

#[test]
fn debug_teleport_keeps_movement_and_does_not_replace_an_occupant() {
    let map = format!("{MAP}[/scenario]").replace("fog=yes", "fog=no");
    let bundle = Bundle::parse(map.as_bytes()).unwrap();
    let start = || Session::new(bundle.start(3, |_| unreachable!()).unwrap());
    let mut live = start();
    let from = Hex { x: 0, y: 0 };
    let to = Hex { x: 3, y: 0 };
    assert!(!live.debug_teleport(from, Hex { x: 4, y: 0 }).unwrap());
    assert!(live.history().is_empty());
    assert!(live.debug_teleport(from, to).unwrap());
    let moved = live.observation().unwrap().units.iter().find(|u| u.position == to).unwrap();
    assert_eq!(moved.moves_left, Some(5));
    let mut loaded = start();
    crate::save_replay::Event::decode(&live.history()[0].encode()).unwrap().apply(&mut loaded).unwrap();
    assert_eq!(loaded.observation(), live.observation());
}

#[test]
fn debug_kill_fires_death_events_and_replays_only_for_visible_targets() {
    use crate::save_replay::Event;
    let map = format!("{MAP}[event]\nname=die\n[gold]\nside=1\namount=17\n[/gold]\n[/event]\n[/scenario]");
    let far = Hex { x: 4, y: 0 };
    let fog = Bundle::parse(map.as_bytes()).unwrap();
    let mut hidden = Session::new(fog.start(3, |_| unreachable!()).unwrap());
    assert!(!hidden.debug_kill(far).unwrap());
    assert!(hidden.history().is_empty());
    let bundle = Bundle::parse(map.replace("fog=yes","fog=no").as_bytes()).unwrap();
    let start = || Session::new(bundle.start(3, |_| unreachable!()).unwrap());
    let mut live = start();
    assert!(live.debug_kill(far).unwrap());
    assert_eq!(live.state(), engine_lite::fixed_match::MatchState::Won(1));
    assert_eq!(live.observation().unwrap().gold, Some(117));
    let mut loaded = start();
    Event::decode(&live.history()[0].encode()).unwrap().apply(&mut loaded).unwrap();
    assert_eq!(live.observation(), loaded.observation());
    assert_eq!(live.state(), loaded.state());
}

#[test]
fn change_side_cycles_a_visible_unit_and_replays_without_access_to_fog() {
    use crate::save_replay::Event;
    let map = format!("{MAP}[/scenario]");
    let bundle = Bundle::parse(map.as_bytes()).unwrap();
    let start = || Session::new(bundle.start(3, |_| unreachable!()).unwrap());
    let mut live = start();
    let hero = Hex { x: 0, y: 0 };
    let enemy = Hex { x: 4, y: 0 };
    assert!(!live.debug_change_side(enemy).unwrap());
    assert!(live.history().is_empty());
    let map = map.replace("fog=yes", "fog=no");
    let visible = Bundle::parse(map.as_bytes()).unwrap();
    let start_visible = || Session::new(visible.start(3, |_| unreachable!()).unwrap());
    let mut live = start_visible();
    let side = |s: &Session| s.observation().unwrap().units.iter().find(|u| u.position == hero).unwrap().side;
    assert!(live.debug_change_side(hero).unwrap());
    assert_eq!(side(&live), 2);
    let mut loaded = start_visible();
    Event::decode(&live.history()[0].encode()).unwrap().apply(&mut loaded).unwrap();
    assert_eq!(side(&loaded), 2);
    assert!(loaded.debug_change_side(hero).unwrap());
    assert_eq!(side(&loaded), 1);
}
const MAP: &str = r#"
[terrain_type]
id=flat
string=Gg
[/terrain_type]
[units]
[unit_type]
id=Peasant
movement=5
vision=0
hitpoints=18
[movement_costs]
flat=1
[/movement_costs]
[attack]
range=melee
damage=5
number=2
[/attack]
[/unit_type]
[/units]
[scenario]
map_data="Xv,Xv,Xv,Xv,Xv,Xv,Xv
Xv,1 Gg,Gg,Gg,Gg,2 Gg,Xv
Xv,Xv,Xv,Xv,Xv,Xv,Xv"
[side]
type=Peasant
id=Kai Krellis
fog=yes
[/side]
[side]
type=Peasant
[/side]
"#;

// The Slavers turn-2 command registers once, hides itself by updating only its
// show_if, speaks, and places the former slaves. Keep one village in this map.
const EVENT: &str = r#"
#textdomain wesnoth-dw
[event]
name=turn 2
[set_menu_item]
id=peasant_revolt_menu_option
description= _ "Inspire the slaves to revolt"
[command]
[set_menu_item]
id=peasant_revolt_menu_option
[show_if]
[not]
[/not]
[/show_if]
[/set_menu_item]
[message]
speaker=Kai Krellis
message= _ "Hear this!"
[/message]
[unit]
generate_name=yes
side=2
type=Peasant
x=2
y=1
[/unit]
[/command]
[/set_menu_item]
[/event]
"#;

#[test]
fn scenario_menu_slavers_registers_on_turn_two_and_replays_one_revolt() {
    let bundle = Bundle::parse(format!("{MAP}{EVENT}[/scenario]").as_bytes()).unwrap();
    let start = || Session::new(bundle.start(27, |_| unreachable!()).unwrap());
    let mut game = start();
    let at = Hex { x: 1, y: 0 };
    assert!(game.scenario_menu(at).is_empty());
    game.apply(Action::EndTurn).unwrap();
    game.apply(Action::EndTurn).unwrap();
    let rows = game.scenario_menu(at);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].1, REVOLT);
    assert_eq!(rows[0].2.text, "Inspire the slaves to revolt");
    assert_eq!(rows[0].2.translations[0].domain, "wesnoth-dw");
    game.activate_scenario_menu(at, REVOLT).unwrap();
    assert_eq!(game.dialogue().unwrap().text, "Hear this!");
    game.dismiss_dialogue();
    assert!(game.scenario_menu(at).is_empty());
    assert_eq!(game.activate_scenario_menu(at, REVOLT), Err(MatchError::ActionUnavailable));
    game.apply(Action::EndTurn).unwrap();
    assert!(game.observation().unwrap().units.iter().any(|u| u.side == 2 && u.position == at));
    let mut replay = start();
    for event in game.history() {
        crate::save_replay::Event::decode(&event.encode()).unwrap().apply(&mut replay).unwrap();
    }
    assert_eq!(game.history(), replay.history());
    assert_eq!(game.observation(), replay.observation());
}

#[test]
fn scenario_menu_unit_filters_use_only_visible_units_and_unknown_conditions_stay_hidden() {
    fn item(id: &str, condition: &str) -> String {
        format!("[set_menu_item]\nid={id}\ndescription={id}\n[show_if]\n{condition}\n[/show_if]\n[command]\n[/command]\n[/set_menu_item]\n")
    }
    let commands = item("visible", "[have_unit]\nx=$x1\ny=$y1\ntype=Peasant\n[/have_unit]")
        + &item("invalid", "[not]\n[have_unit]\nunsupported=condition\n[/have_unit]\n[/not]")
        + &item("cleared", "") + "[clear_menu_item]\nid=cleared\n[/clear_menu_item]\n";
    let events = format!("[event]\nname=start\n{commands}[/event]\n[/scenario]");
    let hidden = "[unit]\ntype=Peasant\nx=4\ny=1\n[/unit]\n";
    let with_enemy = MAP.replace("[side]\ntype=Peasant\n[/side]", &format!("[side]\ntype=Peasant\n{hidden}[/side]"));
    for map in [MAP, with_enemy.as_str()] {
        let bundle = Bundle::parse(format!("{map}{events}").as_bytes()).unwrap();
        let mut game = Session::new(bundle.start(5, |_| unreachable!()).unwrap());
        let ids = |game: &Session<'_>, x| game.scenario_menu(Hex { x, y: 0 }).into_iter().map(|r| r.1.to_owned()).collect::<Vec<_>>();
        assert_eq!(ids(&game, 0), ["visible"]);
        assert_eq!(game.scenario_menu(Hex { x: 0, y: 0 })[0].0, 0);
        assert!(ids(&game, 3).is_empty());
        assert_eq!(game.activate_scenario_menu(Hex { x: 3, y: 0 }, "visible"), Err(MatchError::ActionUnavailable));
    }
}

#[test]
fn scenario_menu_original_test2_spawns_one_orc_on_each_clicked_empty_hex() {
    // Preprocessed command from Wesnoth's test_wml_menu_items_2.
    let event = r#"[event]
name=start
[set_menu_item]
id=test2
description=_"spawn a unit"
[filter_location]
[not]
[filter]
x=$x1
y=$y1
[/filter]
[/not]
[/filter_location]
[command]
[unit]
side=2
type=Orcish Grunt
x=$x1
y=$y1
[/unit]
[/command]
[/set_menu_item]
[/event]
[/scenario]"#;
    let map = MAP.replace("Peasant", "Orcish Grunt").replace("fog=yes", "fog=no");
    let bundle = Bundle::parse(format!("{map}{event}").as_bytes()).unwrap();
    let mut game = Session::new(bundle.start(27, |_| unreachable!()).unwrap());
    let from = Hex { x: 0, y: 0 };
    game.apply(Action::Move { from, to: Hex { x: 1, y: 0 } }).unwrap();
    game.undo_move(|| Ok(Session::new(bundle.start(27, |_| unreachable!())?))).unwrap();
    assert_eq!(game.redo_moves().len(), 1);
    for x in [1, 2] {
        let at = Hex { x, y: 0 };
        assert_eq!(game.scenario_menu(at)[0].2.text, "spawn a unit");
        game.activate_scenario_menu(at, "test2").unwrap();
        assert!(game.redo_moves().is_empty());
        assert!(!game.can_undo_move());
        assert!(game.scenario_menu(at).is_empty());
        assert_eq!(game.activate_scenario_menu(at, "test2"), Err(MatchError::ActionUnavailable));
        assert!(game.observation().unwrap().units.iter().any(|u| u.position == at && u.side == 2 && u.type_id == "Orcish Grunt"));
    }
    assert_eq!(game.observation().unwrap().units.iter().filter(|u| u.side == 2).count(), 3);
}
