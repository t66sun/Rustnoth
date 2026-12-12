use std::{
    env,
    error::Error,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

use engine_lite::{
    fixed_match::{Action, walk::MoveOrder}, hex::Hex, observation::Observation, scenario_bundle::Bundle,
};
use macroquad::{Window, miniquad::conf::Conf, prelude::*};
use rustnoth_gui::{assets::AssetCatalog, choices::options_at, layout::BoardLayout, selection::Selection, session::{Players, Session}};

use camera::BoardCamera;

mod camera;
mod battle_chat;
mod battle_console;
mod campaign_browser;
mod list_scroll;
mod desktop;
mod editor;
mod minimap_buttons;
mod dialog;
mod display_preferences;
mod end_turn;
mod quit;
mod frame_trace;
mod turn_notice;
mod menu;
mod recruit_dialog;
mod map_menus;
mod map_labels;
mod render;
mod setup;
mod story;
mod saved_game;
mod turn_history;
mod replay_viewer;
mod save_dialog;
mod save_map;
mod unit_list;
mod status_table;
mod statistics;
mod scenario_report;
mod screenshot;
mod title_screen;
mod tutorial;
mod artwork;

const USAGE: &str = "rustnoth_gui [--wesnoth-root <directory>]\n\
rustnoth_gui <bundle.cfg> <core.cfg> <seed> [--wesnoth-root <directory>]\n\
rustnoth_gui --campaign <campaign.cfg> <maps-dir> <core.cfg> <seed> [--wesnoth-root <directory>]\n\
rustnoth_gui --skirmish <core.cfg> <seed> [--wesnoth-root <directory>]\n\
rustnoth_gui --title [<campaign.cfg> <maps-dir>] <core.cfg> <seed> [--wesnoth-root <directory>]\n\
rustnoth_gui --screenshot <map> <output.png> [--wesnoth-root <directory>]\n\
Scroll over the board to zoom. Pan with a middle-button drag or the arrow keys.\n\
Press Home to fit the board.\n\
Put --uncapped before the launch arguments to measure rendering without frame pacing.";

fn main() -> ExitCode {
    let (args, uncapped) = launch_arguments(env::args_os().skip(1).collect());
    if let [flag] = args.as_slice()
        && (flag == "--help" || flag == "-h")
    {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if args.first().is_some_and(|flag| flag == "--screenshot") {
        let (map, output, explicit) = match &args[1..] {
            [map, output] => (map, output, None),
            [map, output, flag, root] if flag == "--wesnoth-root" => (map, output, Some(Path::new(root))),
            _ => { eprintln!("{USAGE}"); return ExitCode::FAILURE; }
        };
        let result = desktop::locate(explicit).map_err(Box::<dyn Error>::from)
            .and_then(|root| render::map_png(&root, Path::new(map), Path::new(output)));
        return match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => { eprintln!("{err}"); ExitCode::FAILURE }
        };
    }
    let (window_width, window_height) = desktop::window::initial_size();
    let launch = match Launch::from_args(&args) {
        Ok(data) => data,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let fullscreen = display_preferences::load().unwrap_or_else(|err| {
        eprintln!("Could not read the Rustnoth display preference: {err}");
        false
    });
    let configuration = Conf {
        fullscreen,
        window_title: format!("Rustnoth - {}", launch.title()),
        window_width,
        window_height,
        window_resizable: true,
        ..Conf::default()
    };
    let configuration = sprite_batches(configuration, uncapped);
    #[cfg(windows)]
    let configuration = {
        let mut configuration = configuration;
        if !uncapped { desktop::frame_pacing::adjust(&mut configuration); }
        configuration
    };
    Window::from_config(configuration, async move {
        #[cfg(windows)]
        let _timer = if uncapped {
            None
        } else {
            match desktop::frame_pacing::FrameTicker::start() {
                Ok(timer) => Some(timer),
                Err(error) => {
                    eprintln!("Could not schedule desktop frames: {error}");
                    std::process::exit(1);
                }
            }
        };
        camera::start_drag_input();
        if let Err(error) = frame_trace::start(uncapped) {
            eprintln!("Could not open desktop frame trace: {error}");
            std::process::exit(1);
        }
        macroquad::experimental::coroutines::start_coroutine(screenshot::listen());
        let result = quit::watch_window(Box::pin(async move {
            let outcome = match launch {
                Launch::Title(title) => return title.run().await,
                Launch::Campaign(browser) => browser.run().await?,
                Launch::Board(data) => show_board(data, Players::HotSeat, None).await?,
                Launch::Skirmish(setup) => setup.run().await?,
            };
            if let ScreenExit::Title(title) = outcome { title.run().await?; }
            Ok(())
        })).await;
        if let Err(error) = result {
            eprintln!("{error}");
            std::process::exit(1);
        }
    });
    ExitCode::SUCCESS
}

fn launch_arguments(mut args: Vec<OsString>) -> (Vec<OsString>, bool) {
    let uncapped = args.first().is_some_and(|arg| arg == "--uncapped");
    if uncapped {
        args.remove(0);
    }
    (args, uncapped)
}

fn sprite_batches(window: Conf, uncapped: bool) -> macroquad::conf::Conf {
    // Changing terrain textures starts a fresh GPU buffer pair. Most pairs hold
    // one quad. Consecutive glyphs or sprites sharing a texture can still batch.
    let mut config = macroquad::conf::Conf::from(window);
    if uncapped {
        config.miniquad_conf.platform.swap_interval = Some(0);
    }
    config.draw_call_vertex_capacity = 64 * 4;
    config.draw_call_index_capacity = 64 * 6;
    config
}

#[derive(Debug, Eq, PartialEq)]
struct Options {
    source: Source,
    core: PathBuf,
    seed: u32,
    wesnoth_root: PathBuf,
}

#[derive(Debug, Eq, PartialEq)]
enum Source {
    Title(Option<(PathBuf, PathBuf)>),
    Campaign { file: PathBuf, maps: PathBuf },
    Bundle(PathBuf),
    Skirmish,
}

impl Options {
    fn parse(args: &[OsString]) -> Result<Self, Box<dyn Error>> {
        let (args, root) = match args {
            [rest @ .., flag, root] if flag == "--wesnoth-root" => (rest, PathBuf::from(root)),
            _ => (args, PathBuf::from("../wesnoth_src")),
        };
        let (source, core, seed) = match args {
            [flag, file, maps, core, seed] if flag == "--title" => {
                (Source::Title(Some((file.into(), maps.into()))), core, seed)
            }
            [flag, core, seed] if flag == "--title" => (Source::Title(None), core, seed),
            [flag, file, maps, core, seed] if flag == "--campaign" => {
                (Source::Campaign { file: file.into(), maps: maps.into() }, core, seed)
            }
            [flag, core, seed] if flag == "--skirmish" => (Source::Skirmish, core, seed),
            [file, core, seed] if file != "--campaign" => (Source::Bundle(file.into()), core, seed),
            _ => return Err(USAGE.into()),
        };
        let seed = seed
            .to_str()
            .and_then(|seed| seed.parse().ok())
            .ok_or("seed must be an unsigned 32-bit integer")?;
        Ok(Self { source, core: core.into(), seed, wesnoth_root: root })
    }
}

enum Launch {
    Title(title_screen::TitleScreen),
    Campaign(campaign_browser::Browser),
    Board(BoardData),
    Skirmish(setup::Setup),
}

impl Launch {
    fn from_args(args: &[OsString]) -> Result<Self, Box<dyn Error>> {
        let explicit = match args {
            [] => None,
            [flag, path] if flag == "--wesnoth-root" => Some(Path::new(path)),
            _ => return Options::parse(args).and_then(Self::load),
        };
        let root = desktop::locate(explicit)?;
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis() as u32;
        Ok(Self::Title(title_screen::TitleScreen { root, seed, games: title_screen::Games::Installed }))
    }

    fn load(options: Options) -> Result<Self, Box<dyn Error>> {
        let core = read_file(&options.core)?;
        match options.source {
            Source::Title(campaign) => Ok(Self::Title(title_screen::TitleScreen {
                games: title_screen::Games::Prepared(desktop::GameData { campaign, core }),
                root: options.wesnoth_root, seed: options.seed,
            })),
            Source::Campaign { file, maps } => Ok(Self::Campaign(campaign_browser::Browser::load(
                &file, maps, core, options.wesnoth_root, options.seed,
            )?)),
            Source::Bundle(path) => {
                let source = read_file(&path)?;
                let directory = path.parent().unwrap_or_else(|| Path::new(".")).to_owned();
                Ok(Self::Board(BoardData::from_source(&source, &core, directory, options.wesnoth_root, options.seed)?))
            }
            Source::Skirmish => Ok(Self::Skirmish(setup::Setup::load(options.wesnoth_root, core, options.seed)?)),
        }
    }

    fn title(&self) -> &str {
        match self {
            Self::Title(_) => "The Battle for Wesnoth",
            Self::Campaign(_) => "Campaign scenarios",
            Self::Board(data) => &data.title,
            Self::Skirmish(_) => "Skirmish",
        }
    }
}

struct BoardData {
    chat: battle_chat::Log,
    turn_series: u128,
    save_start: bool,
    labels: map_labels::Labels,
    disallow_recall: bool,
    fresh_command_seeds: bool,
    tutorial_award: Option<title_screen::tutorial_progress::Award>,
    source: Vec<u8>,
    core: Vec<u8>,
    restore: Option<saved_game::Restore>,    lesson: Option<tutorial::Lesson>,
    scenario: Bundle,
    story: Vec<story::Part>,
    default_objectives: render::objectives::ScenarioDefault,
    skip_turn_confirmation: Vec<bool>,
    turn_names: Vec<String>,
    assets: AssetCatalog,
    title: String,
    directory: PathBuf,
    wesnoth_root: PathBuf,
    seed: u32,
}

impl BoardData {
    fn from_source(source: &[u8], core: &[u8], directory: PathBuf, wesnoth_root: PathBuf, seed: u32) -> Result<Self, Box<dyn Error>> {
        let images = wesnoth_root.join("data/core/images");
        if !images.is_dir() {
            return Err(format!("Wesnoth image directory is missing at {}", images.display()).into());
        }
        let (scenario, (assets, title, story, default_objectives, skip_turn_confirmation, turn_names, tutorial_award, fresh_command_seeds, labels, disallow_recall)) =
            Bundle::parse_with_core_and(source, core, |sources| {
                let config = sources.scenario;
                let fresh_command_seeds = sources.bundle.attribute("rustnoth_interactive_rng") == Some("yes")
                    && sources.bundle.attribute("random_mode").unwrap_or_default().is_empty();
                let assets = AssetCatalog::from_board(&wesnoth_root, sources)?;
                let title = config.attribute("name").filter(|name| !name.is_empty()).unwrap_or("Scenario").to_owned();
                let story = story::read(config, &title);
                Ok((assets, title, story, render::objectives::ScenarioDefault::read(config), end_turn::side_overrides(config),
                    turn_notice::names(config), title_screen::tutorial_progress::Award::from_victory(config),
                    fresh_command_seeds, map_labels::Labels::new(config),
                    matches!(config.attribute("disallow_recall"), Some("yes" | "true" | "1"))))
            })?;
        Ok(Self {
            turn_series: turn_history::new_series(),
            save_start: false,
            labels,
            chat: Default::default(),
            disallow_recall,
            source: source.to_vec(), core: core.to_vec(), restore: None,
            fresh_command_seeds,
            scenario,
            lesson: None,
            tutorial_award,
            story,
            default_objectives,
            skip_turn_confirmation,
            turn_names,
            assets,
            title,
            directory,
            wesnoth_root,
            seed,
        })
    }
}

fn read_file(path: &Path) -> Result<Vec<u8>, Box<dyn Error>> {
    fs::read(path).map_err(|error| format!("could not read {} ({error})", path.display()).into())
}

type LoadedGame = (Box<BoardData>, Players);

enum ScreenExit {
    Back,
    Title(title_screen::TitleScreen),
    Desktop,
}

enum BoardExit {
    Finished(Option<(String, bool)>),
    Load(LoadedGame),
    Quit(ScreenExit),
}

fn quit_to_title(root: PathBuf, seed: u32) -> BoardExit {
    BoardExit::Quit(ScreenExit::Title(title_screen::TitleScreen {
        root, seed, games: title_screen::Games::Installed,
    }))
}

async fn show_board(mut data: BoardData, mut players: Players,
    mut initial_route: Option<(&campaign_browser::Browser, engine_lite::fixed_match::carryover::CampaignCarryover)>,
) -> Result<ScreenExit, Box<dyn Error>> {
    loop {
        let restored = data.restore.as_mut().map(saved_game::Restore::take_campaign).transpose()?.flatten();
        let fresh = initial_route.take();
        let mut journey = match restored {
            Some((ref browser, roster)) => Some((browser, roster)),
            None => fresh,
        };
        loop {
            let current = journey.as_mut().map(|(browser, roster)| (*browser, roster));
            // The title and setup screens suspend while this large battlefield future runs.
            // Keep its state on the heap throughout play, including debug builds on Windows.
            match Box::pin(play_board(data, players, current)).await? {
                BoardExit::Quit(destination) => return Ok(destination),
                BoardExit::Finished(None) => return Ok(ScreenExit::Back),
                BoardExit::Finished(Some((next, save_start))) => {
                    let (browser, roster) = journey.as_mut().ok_or("Missing campaign route")?;
                    data = browser.board(&next, roster)?;
                    data.save_start = save_start;
                    next_frame().await;
                }
                BoardExit::Load((board, controllers)) => {
                    data = *board;
                    players = controllers;
                    break;
                }
            }
        }
    }
}

async fn play_board(mut data: BoardData, players: Players, journey: Option<(&campaign_browser::Browser, &mut engine_lite::fixed_match::carryover::CampaignCarryover)>) -> Result<BoardExit, Box<dyn Error>> {
    frame_trace::mark("board_enter");
    let _quit_guard = quit::InBattle::enter(&data.wesnoth_root);
    let (browser, mut carryover) = journey.unzip();
    let campaign = browser.is_some();
    let mut restore = data.restore.take();
    let resumed = restore.is_some();
    let mut replay_route = restore.as_mut().and_then(|slot| slot.replay_roster.take());
    // Starting the scenario consumes its incoming veterans. Keep the opening state
    // for manual saves even when the player has disabled automatic victory replays.
    let opening_roster = carryover.as_deref().map(|route| route.replay_roster());
    let mut save_victory_replay = campaign && display_preferences::save_replays()?;
    let mut saved_map = None;
    let game = data.scenario.start_with_controllers(data.seed, |name| {
        let map = match &restore {
            Some(checkpoint) => checkpoint.map.clone().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData,"Saved scenario is missing its external map"))?,
            None => fs::read_to_string(data.directory.join(name))?,
        };
        saved_map = Some(map.clone());
        Ok(map)
    }, replay_route.as_mut().or(carryover.as_deref_mut()), players == Players::Campaign)?;
    let mut session = Session::with_players(game, players);
    frame_trace::mark("session_created");
    if data.fresh_command_seeds { session.enable_fresh_command_seeds(); }
    let mut selection = Selection::default();
    let mut teleport_from = None;
    let mut camera = BoardCamera::default();
    let mut minimap_drag = render::minimap::Drag::default();
    let speed = display_preferences::speed::Speed::load()?;
    let mouse_scroll_threshold = title_screen::profile::mouse_scroll_threshold(
        &title_screen::profile::read_profile().unwrap_or_default(),
    );
    let mut skip_ai = display_preferences::skip_ai_moves()?;
    let preference_dir = display_preferences::config_directory()?;
    let mut locale = title_screen::locale::Locale::load(&data.wesnoth_root, title_screen::locale::saved(&preference_dir)?)?;
    data.labels.localize(&data.wesnoth_root, &mut locale);
    frame_trace::mark("art_begin");
    let mut art = render::BoardArt::new(&data.wesnoth_root, speed, &locale)?;
    frame_trace::mark("art_ready");
    let profile = title_screen::profile::read_profile().unwrap_or_default();
    let saves = saved_game::directory()?;
    let mut message = None;
    let mut turn_history = turn_history::History::new(data.turn_series, &profile);
    if let Err(error) = turn_history.refresh(&saves) { message = Some(format!("Could not list turn saves: {error}")); }
    if data.save_start && let Some((b,r)) = browser.zip(opening_roster.as_ref()) {
        let save = saved_game::write_slot(&saves,&data.title,&data,players,saved_map.as_deref(),session.history(),session.redo_moves(),None,None,
            Some(saved_game::CampaignSave::Checkpoint(b,r,session.tutorial_hint())),Some(0));
        if let Err(error) = save.and_then(|slot| turn_history.record(0,slot)) { message=Some(format!("Save failed: {error}")); }
    }
    if let Some(checkpoint) = restore {
        if replay_route.is_some() || checkpoint.watch_replay {
            let mut labels = std::mem::take(&mut data.labels);
            replay_viewer::watch(&mut session, &checkpoint.events, &data, &mut labels, &mut locale, &mut art, &mut camera, None).await?;
            return Ok(BoardExit::Finished(None));
        }
        if let Some((lesson, hints)) = data.lesson.as_mut().zip(checkpoint.tutorial_hints) {
            lesson.resume(&mut session, &checkpoint.events, hints, &data.wesnoth_root, &mut locale)?;
        } else {
            for event in checkpoint.events { event.apply(&mut session)?; }
        }
        session.restore_redo(checkpoint.redo);
        if let Some(view) = session.observation() {
            if let Some(hex) = checkpoint.selected { selection.select_own(hex,view); }
            camera.update(render::board_viewport(),view,false);
            if let Some(focus) = checkpoint.camera { camera.restore(focus); }
        }
        if let Some(events) = checkpoint.turn_replay {
            let mut lesson = data.lesson.take();
            let mut labels = std::mem::take(&mut data.labels);
            replay_viewer::watch(&mut session, &events, &data, &mut labels, &mut locale, &mut art, &mut camera, lesson.as_mut()).await?;
            data.labels = labels;
            data.lesson = lesson;
            selection.clear();
            next_frame().await;
        }
    } else {
        if let Some(lesson) = &mut data.lesson { lesson.start(&mut session, &data.wesnoth_root, &mut locale); }
        story::show(&data.story, &data.assets, &data.wesnoth_root, art.font.as_ref(), locale.ui("Skip")).await;
    }
    frame_trace::mark("initial_assets_begin");
    if let Some(observation) = session.observation() {
        art.load(observation, &data.assets, &session);
    }
    frame_trace::mark("initial_assets_ready");
    let mut menu: Option<menu::Menu> = None;
    let mut dialogue_page = 0;
    let mut confirmed_action = None;
    let mut after_walk: Option<(engine_lite::fixed_match::attack_preview::AttackPreview, Option<String>)> = None;
    let mut confirmed_end_turn = false;
    let turn_confirmation = end_turn::Mode::load(&preference_dir)?;
    let mut notify_turn = display_preferences::turn_dialog()?;
    let mut notified = None;
    let mut battle_dialogs = title_screen::BattleDialogs::new(&data.wesnoth_root);
    let mut end_report_shown = false;
    // Replay playback returns above. Read the award from the original scenario.
    let mut tutorial_award = data.lesson.as_ref().and_then(|lesson| lesson.victory_award).or(data.tutorial_award);
    let mut top_art = map_menus::Art::new(&data.wesnoth_root, &locale, art.font.as_ref());
    top_art.update_shortcuts(battle_dialogs.displayed_shortcuts());
    let mut top_menu = map_menus::State::default();
    let mut recent_chat = None;
    let mut archived_turn = if resumed { turn_history::playing_turn(&session) } else { None };
    // Combat plays after the action is committed. Keep the controls the viewer
    // last saw until the final strike or a skip returns to the updated board.
    let end_label = locale.game("End Turn").to_owned();
    let end_scenario = locale.game("End Scenario").to_owned();
    let mut visible_turn_label = None;
    let mut turn_enabled = true;
    let mut visible_prompt = String::new();
    let mut planning_on_start = display_preferences::planning_on_start()?;
    session.enable_combat_playback();
    loop {
        let now = (get_time() * 1000.0) as u64;
        let walking = art.walk.advance(now, is_key_pressed(KeyCode::Escape) || is_key_pressed(KeyCode::Space));
        let dialogue_open = !walking && session.dialogue().is_some();
        if !walking && !dialogue_open && let Some(turn) = turn_history::playing_turn(&session)
            && archived_turn.replace(turn) != Some(turn) && turn_history.enabled() {
            let name = format!("{}-{}{}", data.title, locale.game("Auto-Save"), turn.round);
            let kind = browser.zip(opening_roster.as_ref()).map(|(b,r)| saved_game::CampaignSave::Checkpoint(b,r,session.tutorial_hint()));
            let save = saved_game::write_slot(&saves, &name, &data, players, saved_map.as_deref(),
                session.history(), session.redo_moves(), camera.checkpoint(), selection.unit(), kind, Some(turn.round));
            if let Err(error) = save.and_then(|slot| turn_history.record(turn.round, slot)) {
                message = Some(format!("Autosave failed: {error}"));
            }
        }
        if notify_turn && !walking && !dialogue_open
            && let Some(turn) = turn_notice::new_turn(session.state(), !session.legal_actions().is_empty(), notified) {
            minimap_drag.cancel();
            notified = Some(turn);
            let name = data.turn_names.get(turn.side - 1).map(String::as_str).unwrap_or("");
            let message = locale.game("It is now $name|’s turn").replace("$name|", name);
            turn_notice::show(&data.wesnoth_root, art.font.as_ref(), &message).await;
            continue;
        }
        let mut commands = map_menus::available(
            session.observation().is_some(),
            session.observation().is_some_and(|view| view.units.iter().any(|unit| unit.side == view.side)),
            session.observation().and_then(|v| map_menus::next_unit(v, selection.unit())).is_some(),
            session.castle_entries(),
        );
        if session.can_undo_tutorial_move() || data.lesson.as_ref().and_then(|lesson| lesson.undo_from(&session)).is_some()
            || data.lesson.is_none() && session.can_undo_move() {
            commands.push(map_menus::Command::Undo);
        }
        if data.lesson.is_none() && !session.redo_moves().is_empty() { commands.push(map_menus::Command::Redo); }
        if session.can_show_enemy_moves() {
            commands.extend([map_menus::Command::ShowEnemyMoves, map_menus::Command::BestEnemyMoves]);
        }
        if !session.legal_actions().is_empty() {
            if std::mem::take(&mut planning_on_start) { session.whiteboard.active = true; }
            let invert = is_key_pressed(KeyCode::Tab) && menu.is_none() && !walking
                && !dialogue_open && !session.has_objective_notice() && after_walk.is_none();
            session.whiteboard.invert_while_held(invert, is_key_down(KeyCode::Tab));
            commands.push(map_menus::Command::Planning(session.whiteboard.active));
            if session.whiteboard.has_ready() {
                commands.extend([map_menus::Command::ExecuteAllPlans, map_menus::Command::ExecutePlan]);
            }
            if !session.whiteboard.is_empty() {
                commands.push(map_menus::Command::DeletePlan);
            }
        }
        let hovered = camera.hex_at(top_menu.target_point(Vec2::from(mouse_position()).to_array()));
        if session.whiteboard.hovered_index(hovered).is_some() {
            commands.extend([map_menus::Command::MovePlanUp, map_menus::Command::MovePlanDown]);
        }
        if session.observation().is_some() { commands.push(map_menus::Command::LabelSettings); }
        if let Some(sites) = session.empty_recall_sites() {
            let target = hovered.filter(|at| session.whiteboard.can_place_at(*at));
            map_menus::empty_recall_commands(&mut commands, target, sites);
        }
        let described = session.observation().and_then(|view| {
            map_menus::described_unit(hovered, selection.unit(), |at| view.units.iter().any(|u| u.position == at))
        });
        let terrain_command = session.observation().and_then(|view| map_menus::terrain_command(hovered, &view.tiles));
        let continuation = [hovered, selection.unit()].into_iter().flatten().find_map(|from| {
            session.interrupted_move(from).map(|order| map_menus::Command::ContinueMove(from, order.destination))
        });
        let mut leader_offers = None;
        if menu.is_none() {
            commands.extend(continuation);
            if let Some(target) = hovered {
                leader_offers = map_menus::context_castle_commands(&mut commands, target, &session);
                if battle_console::debug_enabled() && !session.legal_actions().is_empty()
                    && session.observation().is_some_and(|view| view.tiles.iter().any(|t| t.position == target && t.visible))
                {
                    commands.push(map_menus::Command::ChangeSide(target));
                    commands.push(map_menus::Command::CreateUnit(target));
                    commands.push(map_menus::Command::KillUnit(target));
                    commands.push(map_menus::Command::TeleportUnit(target));
                }
                for (index, _, label, image) in session.scenario_menu(target) {
                    top_art.prepare_scenario(index, label, image, &data.assets, &data.wesnoth_root,
                        &mut locale, art.font.as_ref());
                    commands.push(map_menus::Command::Scenario(index, target));
                }
            }
            if let Some(command) = terrain_command { commands.push(command); }
            if let Some(at) = described {
                commands.push(map_menus::Command::Describe(at));
                if session.renamable_name(at).is_some() {
                    commands.push(map_menus::Command::Rename(at));
                }
            }
        }
        if let Some(delayed) = session.shroud_updates_delayed() {
            commands.push(map_menus::Command::DelayShroud(delayed));
            if delayed { commands.push(map_menus::Command::UpdateShroud); }
        }
        let resume_selected = selection.unit() == hovered && continuation.is_some();
        let can_open_context = session.observation().is_some() && hovered.is_some() && (selection.unit().is_none() || resume_selected)
            && teleport_from.is_none() && menu.is_none()
            && session.enemy_reach().is_none();
        let auto_objectives = !walking && session.has_objective_notice();
        if menu.is_none() && !session.has_computer_action() && let Some(view) = session.observation() {
            if let Some(at) = hovered.filter(|at| data.labels.editable(*at, view)
                && !data.lesson.as_ref().is_some_and(|lesson| lesson.locked_label(*at))) {
                commands.push(map_menus::Command::SetLabel(at));
            }
            commands.push(map_menus::Command::ClearLabels);
        }
        if top_menu.needs_turn_entries() {
            let round = match session.state() {
                engine_lite::fixed_match::MatchState::Playing(turn) => turn.round,
                _ => i32::MAX,
            };
            turn_history.commands(round, &mut commands);
            commands.push(map_menus::Command::SaveLoadHelp);
        }
        top_art.prepare(&commands, &locale, art.font.as_ref());
        // Finish the selected attack before accepting another order or ending a batch.
        let accepting_orders = !walking && !dialogue_open && !auto_objectives && after_walk.is_none();
        let mut top = if accepting_orders { top_menu.input(&commands, can_open_context, &top_art) } else { map_menus::Response {handled:false,command:None} };
        let keyboard_order = accepting_orders && !top.handled && menu.is_none();
        if keyboard_order && let Some(command) = map_menus::order_shortcut(&commands, is_key_pressed, is_key_down) {
            top = map_menus::Response { handled: true, command: Some(command) };
        } else if keyboard_order && battle_console::shortcut(is_key_pressed, is_key_down, std::iter::from_fn(get_char_pressed)) {
            top = map_menus::Response { handled: true, command: Some(map_menus::Command::EnterCommand) };
        }
        let show_objectives = auto_objectives || session.observation().is_some() && accepting_orders
            && (top.command == Some(map_menus::Command::Objectives) || !top.handled && render::objectives::hotkey());
        let unit_list = top.command == Some(map_menus::Command::UnitList)
            || accepting_orders && !show_objectives && !top.handled && commands.contains(&map_menus::Command::UnitList)
                && is_key_pressed(KeyCode::U) && (is_key_down(KeyCode::LeftAlt) || is_key_down(KeyCode::RightAlt));
        let battle_dialog = match top.command {
            Some(map_menus::Command::Dialog(dialog)) => Some(dialog),
            None if accepting_orders && !top.handled && !show_objectives && !unit_list && menu.is_none() =>
                battle_dialogs.shortcut(),
            _ => None,
        };
        let modal_input = !accepting_orders || top.handled || show_objectives || unit_list || battle_dialog.is_some();
        let replay = top.command == Some(map_menus::Command::SaveReplay);
        let save = menu.is_none()
            && (replay || top.command == Some(map_menus::Command::Save) || !modal_input && save_dialog::save_pressed());
        let unit_command = top.command.or_else(|| {
            if !modal_input && !save && menu.is_none() && map_menus::command_hotkey(KeyCode::T) {
                terrain_command
            } else if !modal_input && !save && menu.is_none() && is_key_pressed(KeyCode::D) {
                map_menus::unit_shortcut(described, is_key_down)
            } else {
                None
            }
        });
        let describe = session.observation().and_then(|view| match unit_command {
            Some(map_menus::Command::DescribeTerrain(at)) => render::terrain_for_report(&view.tiles, at)
                .map(|code| title_screen::HelpTarget::Terrain(code.to_owned())),
            Some(map_menus::Command::Describe(at)) => view.units.iter().find(|u| u.position == at)
                .map(|u| title_screen::HelpTarget::Unit(u.type_id.clone())),
            _ => None,
        });
        let label_action = match top.command {
            Some(cmd @ (map_menus::Command::SetLabel(_) | map_menus::Command::ClearLabels | map_menus::Command::LabelSettings)) => Some((cmd, false)),
            None if !modal_input && menu.is_none() => map_labels::shortcut(&commands),
            _ => None,
        };
        let rename = match top.command {
            Some(map_menus::Command::Rename(at)) => Some(at),
            _ => None,
        };
        let quit = match top.command {
            Some(map_menus::Command::Quit) => Some(quit::Destination::Title),
            Some(map_menus::Command::QuitDesktop) => Some(quit::Destination::Desktop),
            None if !modal_input && menu.is_none() && !save && describe.is_none() => {
                if teleport_from.is_none() && is_key_pressed(KeyCode::Escape) { Some(quit::Destination::Title) }
                else { battle_dialogs.quit_shortcut() }
            }
            _ => None,
        };
        let input_blocked = modal_input || save || describe.is_some() || label_action.is_some() || rename.is_some() || quit.is_some();
        if !input_blocked && is_key_pressed(KeyCode::G)
            && (is_key_down(KeyCode::LeftControl) || is_key_down(KeyCode::RightControl)
                || cfg!(target_os = "macos") && (is_key_down(KeyCode::LeftSuper) || is_key_down(KeyCode::RightSuper))) {
            match display_preferences::save_grid(!art.show_grid) {
                Ok(()) => art.show_grid = !art.show_grid,
                Err(error) => message = Some(format!("Could not save grid preference: {error}")),
            }
        }
        if menu.is_none() && (top.command == Some(map_menus::Command::ShowEnemyMoves)
            || !input_blocked && map_menus::enemy_moves_hotkey()) {
            session.show_enemy_moves(camera.hex_at(Vec2::from(mouse_position()).to_array()));
        } else if menu.is_none() && (top.command == Some(map_menus::Command::BestEnemyMoves)
            || !input_blocked && map_menus::command_hotkey(KeyCode::B)) {
            session.show_best_enemy_moves(camera.hex_at(Vec2::from(mouse_position()).to_array()));
        }
        let mut denial_message = None;
        let board_command = top.command.or_else(|| {
            if !input_blocked && menu.is_none() { map_menus::zoom_hotkey() } else { None }
        });
        let mut planned_action = None;
        if board_command.is_some() || is_key_pressed(KeyCode::Escape) || is_mouse_button_pressed(MouseButton::Right) {
            teleport_from = None;
        }
        match board_command {
            Some(map_menus::Command::TeleportUnit(at)) => {
                selection.clear();
                teleport_from = Some(at).filter(|_| session.observation()
                    .is_some_and(|view| view.units.iter().any(|unit| unit.position == at)));
            }
            Some(command @ (map_menus::Command::ChangeSide(at) | map_menus::Command::KillUnit(at))) => {
                let changed = if matches!(command, map_menus::Command::KillUnit(_)) {
                    session.debug_kill(at)?
                } else {
                    session.debug_change_side(at)?
                };
                if changed {
                    selection.clear();
                    if let Some(view) = session.observation() { art.load(view, &data.assets, &session); }
                }
            }
            Some(map_menus::Command::Scenario(index, at)) => {
                if let Some((_, id, _, _)) = session.scenario_menu(at).into_iter().find(|row| row.0 == index) {
                    let id = id.to_owned();
                    session.activate_scenario_menu(at, &id)?;
                    selection.clear();
                    if let Some(view) = session.observation() { art.load(view, &data.assets, &session); }
                }
            }
            Some(map_menus::Command::Planning(active)) => {
                if selection.unit().is_some_and(|at| session.whiteboard.ghost_at(at)) { selection.clear(); }
                session.whiteboard.active = !active;
                art.announce_planning(!active, &data.wesnoth_root, &locale);
                menu = None;
            }
            Some(map_menus::Command::ExecuteAllPlans) => {
                session.whiteboard.start_batch(rustnoth_gui::session::whiteboard::AfterMoves::Stop);
                planned_action = session.whiteboard.next_batch_action();
            }
            Some(map_menus::Command::ExecutePlan) => {
                planned_action = session.whiteboard.take_action(selection.unit(), hovered);
            }
            Some(map_menus::Command::DeletePlan) => {
                let ghost = selection.unit().is_some_and(|at| session.whiteboard.ghost_at(at));
                session.whiteboard.delete(selection.unit(), hovered);
                if ghost { selection.clear(); }
            }
            Some(map_menus::Command::MovePlanUp) => session.whiteboard.reorder(hovered, true),
            Some(map_menus::Command::MovePlanDown) => session.whiteboard.reorder(hovered, false),
            Some(command @ (map_menus::Command::DelayShroud(_) | map_menus::Command::UpdateShroud)) => {
                match command {
                    map_menus::Command::UpdateShroud => { session.update_shroud_now(); }
                    _ => { session.toggle_shroud_updates(); }
                }
                if let Some(view) = session.observation() { art.load(view, &data.assets, &session); }
            }
            Some(map_menus::Command::ZoomIn) => camera.step_zoom(true),
            Some(map_menus::Command::ZoomOut) => camera.step_zoom(false),
            Some(map_menus::Command::ZoomDefault) => camera.toggle_default_zoom(),
            Some(command @ (map_menus::Command::Undo | map_menus::Command::Redo)) => {
                let restart = || -> Result<_, Box<dyn Error>> {
                    let mut route = opening_roster.as_ref()
                        .and_then(engine_lite::fixed_match::carryover::CampaignCarryover::from_replay_roster);
                    let game = data.scenario.start_with_controllers(data.seed, |name| match &saved_map {
                        Some(map) => Ok(map.clone()),
                        None => fs::read_to_string(data.directory.join(name)),
                    }, route.as_mut(), players == Players::Campaign)?;
                    Ok(Session::with_players(game, players))
                };
                let from = if command == map_menus::Command::Redo {
                    session.redo_move()?
                } else if let Some(lesson) = &mut data.lesson {
                    lesson.undo(&mut session, restart)?
                } else if session.can_undo_tutorial_move() {
                    session.undo_tutorial_move(restart)?
                } else {
                    session.undo_move(restart)?
                };
                if let Some(from) = from {
                    data.labels.rewind_steps(session.history().len());
                    if data.fresh_command_seeds { session.enable_fresh_command_seeds(); }
                    session.enable_combat_playback();
                    selection.clear();
                    if let Some(view) = session.observation() {
                        selection.select_own(from, view);
                        art.load(view, &data.assets, &session);
                    }
                    menu = None;
                    message = None;
                }
            }
            Some(map_menus::Command::NextUnit) => {
                session.clear_enemy_moves();
                if let Some(view) = session.observation() && let Some(hex) = map_menus::next_unit(view, selection.unit()) {
                    selection.select_own(hex, view);
                    camera.center_world([hex.x as f32 * 0.75 + 0.5, hex.y as f32 + hex.x.rem_euclid(2) as f32 * 0.5 + 0.5]);
                    menu = None;
                }
            }
            Some(map_menus::Command::Recall | map_menus::Command::RecallAt(_)) if session.empty_recall_sites().is_some() => {
                denial_message = Some(locale.game(if data.disallow_recall { "You are separated from your soldiers and may not recall them." }
                    else { "There are no troops available to recall.\n(You must have veteran survivors from a previous scenario.)" }).to_owned());
            }
            Some(cmd @ (map_menus::Command::Recruit | map_menus::Command::RecruitAt(_) | map_menus::Command::Recall | map_menus::Command::RecallAt(_))) => {
                let (target, actions) = match cmd {
                    map_menus::Command::RecruitAt(hex) | map_menus::Command::RecallAt(hex) =>
                        (Some(hex), leader_offers.as_deref().unwrap_or(session.legal_actions())),
                    _ => (map_menus::destination(cmd, session.castle_actions(),
                        if keyboard_order { hovered.or(selection.unit()) } else { selection.unit() }), session.legal_actions()),
                };
                if let Some(view) = session.observation()
                    && let Some(hex) = target {
                    selection.clear();
                    let mut options = options_at(&selection,hex,view,actions,&data.assets,|id| session.recall_option(id));
                    options.retain(|option| matches!((cmd,&option.action),
                        (map_menus::Command::Recruit | map_menus::Command::RecruitAt(_),Action::Recruit{..}) |
                        (map_menus::Command::Recall | map_menus::Command::RecallAt(_),Action::Recall{..})));
                    menu = menu::Menu::new(hex, options, |_|Vec::new());
                }
                if menu.is_none() && matches!(cmd, map_menus::Command::Recall | map_menus::Command::RecallAt(_)) {
                    denial_message = Some(locale.game("You currently can’t recall at the highlighted location.").to_owned());
                }
            }
            _ => {}
        }
        if !input_blocked && is_key_pressed(KeyCode::Escape) {
            menu = None;
        }
        if !input_blocked && is_mouse_button_pressed(MouseButton::Right) {
            session.dismiss_enemy_moves(camera.hex_at(Vec2::from(mouse_position()).to_array()));
            selection.clear();
            menu = None;
            message = None;
        }
        let (mouse_x, mouse_y) = mouse_position();
        let pointer = vec2(mouse_x, mouse_y);
        let mut briefing_scroll = false;
        art.briefing_highlight = None;
        let mut minimap_action = false;
        if let Some(observation) = session.observation() {
            let reset = is_key_pressed(KeyCode::Home) && !dialogue_open && !top.handled;
            camera.update(render::board_viewport(), observation, reset);
            if let Some(focus) = session.dialogue().and_then(|line| line.focus) {
                briefing_scroll = camera.scroll_briefing(focus, get_frame_time(), art.speed.scroll, art.animation_rate());
                if !briefing_scroll { art.briefing_highlight = Some(focus.hex); }
            }
            let mut walk_camera_taken = false;
            if !reset && !input_blocked {
                camera.scroll([mouse_x, mouse_y], mouse_wheel().1);
                match art.drag_minimap(&mut minimap_drag, observation, &mut camera) {
                    Ok(handled) => minimap_action = handled,
                    Err(error) => { message = Some(error.to_string()); minimap_action = true; }
                }
                let horizontal = is_key_down(KeyCode::Left) as i32 - is_key_down(KeyCode::Right) as i32;
                let vertical = is_key_down(KeyCode::Up) as i32 - is_key_down(KeyCode::Down) as i32;
                let edge = if menu.is_none() && !is_mouse_button_down(MouseButton::Middle) {
                    top_menu.vertical_edge_scroll(pointer, vec2(screen_width(), screen_height()), mouse_scroll_threshold)
                } else {
                    0
                };
                let distance = art.speed.pan_distance(get_frame_time());
                camera.pan([horizontal as f32 * distance, (vertical + edge) as f32 * distance]);
            } else if walking && !reset && menu.is_none()
                && session.dialogue().is_none() && !session.has_objective_notice()
            {
                minimap_drag.cancel();
                let before_drag = camera.checkpoint();
                camera.drag_input(true, 1.0);
                // A complete drag can move the camera and release in one frame.
                walk_camera_taken = camera.dragging() || camera.checkpoint() != before_drag;
            } else {
                minimap_drag.cancel();
                camera.drag_input(false, 1.0);
            }
            if walking && let Some(next) = art.walk.camera_target(now, walk_camera_taken) {
                camera.show_movement_hex(next);
            }
        } else {
            minimap_drag.cancel();
            camera.drag_input(false, 1.0);
        }
        let input_blocked = input_blocked || minimap_action;
        if frame_trace::enabled() {
            if dialogue_open && !briefing_scroll {
                frame_trace::ready("dialogue_ready");
            } else if !input_blocked && menu.is_none() && !session.legal_actions().is_empty() {
                frame_trace::ready("map_ready");
            }
        }
        let mut ai_walk = None;
        let ai_start = (frame_trace::enabled() && !input_blocked && session.has_computer_action())
            .then(|| {
                frame_trace::input("ai_action_begin");
                std::time::Instant::now()
            });
        let computer_acted = !input_blocked
            && session.play_computer_recording_walk((!skip_ai).then_some(&mut ai_walk))?;
        if computer_acted && let Some(start) = ai_start {
            frame_trace::record("ai_action_us", start.elapsed().as_micros() as i64);
        }
        if computer_acted && let Some(lesson) = &mut data.lesson {
            lesson.after_computer(&mut session);
        }
        if computer_acted && let Some(view) = session.observation() {
            art.load(view, &data.assets, &session);
            if let Some(walk) = ai_walk { art.start_observed_walk(walk, &data.assets); }
        }
        let mut clicked = !input_blocked && !computer_acted && is_mouse_button_pressed(MouseButton::Left);
        if data.lesson.is_none() && !input_blocked && !computer_acted && unit_command == Some(map_menus::Command::Disband) {
            menu = menu::Menu::disband(&session, |id| data.assets.unit_name(id).unwrap_or(id).to_owned());
            if menu.is_some() {
                selection.clear();
                message = None;
            }
        }
        let follows_pointer = pointer_previews_follow(camera.dragging(), clicked);
        let under_mouse = if follows_pointer && !input_blocked {
            camera.hex_at([mouse_x, mouse_y])
        } else {
            None
        };
        if clicked && let Some(from) = teleport_from.take() && let Some(to) = under_mouse {
            clicked = false;
            if session.debug_teleport(from, to)? && let Some(view) = session.observation() {
                art.load(view, &data.assets, &session);
            }
        }
        let hovered = selection.unit().zip(under_mouse)
            .filter(|_| !computer_acted && menu.is_none());
        let allow_move_attack = data.lesson.as_ref().is_none_or(tutorial::Lesson::permits_move_attack);
        session.track_pointer(hovered, allow_move_attack);
        if planned_action.is_none() && !input_blocked && menu.is_none() && !computer_acted {
            planned_action = session.whiteboard.next_batch_action();
        }
        let can_end = session.legal_actions().contains(&Action::EndTurn);
        let denial = data.lesson.as_ref().and_then(|lesson| lesson.end_turn_denial(&session))
            .or_else(|| session.tutorial_end_turn_denial());
        let show_end = can_end || denial.is_some();
        if campaign && session.human_won() && let Some(award) = tutorial_award.take() {
            if let Err(e) = award.record(&data.wesnoth_root, &preference_dir) {
                message = Some(format!("Could not record tutorial achievement: {e}"));
            }
        }
        let next = if campaign && !input_blocked { session.next_scenario() } else { None };
        let final_victory = campaign && session.final_victory_ready(end_report_shown);
        let button = render::end_turn_button(screen_width(), screen_height(), show_end || next.is_some() || final_victory);
        if !input_blocked && (next.is_some() || final_victory) && !save_victory_replay && (is_key_pressed(KeyCode::Enter)
            || clicked && button.is_some_and(|bounds| bounds.contains(pointer)))
        {
            if let Some(route) = carryover.as_deref_mut() { session.store_campaign_survivors(route); }
            return Ok(BoardExit::Finished(next.map(|id| (id.to_owned(), session.save_next_scenario_start()))));
        }
        let menu_action = menu.as_mut().filter(|_| !input_blocked).and_then(|menu| {
            let area = render::menu_area();
            if is_key_pressed(KeyCode::P)
                || (clicked && menu.advancement_button(area).is_some_and(|bounds| bounds.contains(pointer)))
            {
                menu.cycle_advancement();
            }
            if is_key_pressed(KeyCode::Tab) {
                menu.cycle();
            }
            let action = if is_key_pressed(KeyCode::Enter) {
                Some(menu.focused_action().clone())
            } else if clicked {
                menu.action_at(pointer, area).cloned()
            } else {
                None
            }?;
            menu.activate(action)
        });
        let mut followup_advancement = None;
        let mut end_prompt = None;
        let mut attack_dialog = None;
        let mut selected_student = false;
        let mut requested = if planned_action.is_some() {
            None
        } else if let Some(map_menus::Command::ContinueMove(from, to)) = board_command {
            Some(Action::Move { from, to })
        } else if std::mem::take(&mut confirmed_end_turn) {
            Some(Action::EndTurn)
        } else if let Some(action) = confirmed_action.take() {
            Some(action)
        } else if !walking && let Some((preview, advancement)) = after_walk.take() {
            followup_advancement = advancement;
            if session.can_finish_attack(&preview) {
                Some(Action::Attack(preview.choice))
            } else {
                session.whiteboard.stop_batch();
                None
            }
        } else if !input_blocked && !computer_acted && show_end
            && (end_turn::modifier_down() && is_key_pressed(KeyCode::Space)
                || (clicked && button.is_some_and(|bounds| bounds.contains(pointer))))
        {
            if let Some(command) = denial {
                denial_message = Some(if command.attribute("reason").unwrap_or_default().is_empty() {
                    locale.game("You cannot end your turn yet!").to_owned()
                } else {
                    locale.attribute(&data.wesnoth_root, command, "reason", "")
                });
                None
            } else {
                end_prompt = turn_confirmation.prompt(&session, &data.skip_turn_confirmation);
                end_prompt.is_none().then_some(Action::EndTurn)
            }
        } else if let Some(Action::Recall { unit_id, to }) = menu_action {
            menu = None;
            match session.request_recall(unit_id, to) {
                Ok(None) => {
                    selection.clear();
                    if let Some(view) = session.observation() {
                        art.load_placements(&session.whiteboard, view.side, &data.assets);
                    }
                    None
                }
                Ok(action) => action,
                Err(cost) => {
                    denial_message = Some(locale.game_plural(
                        "You must have at least 1 gold piece to recall a unit.",
                        "You must have at least $cost gold pieces to recall this unit.",
                        cost as u64,
                    ).replace("$cost", &cost.to_string()));
                    None
                }
            }
        } else if menu_action.is_some() {
            menu_action
        } else if clicked
            && let Some(observation) = session.observation()
            && let Some(position) = under_mouse
        {
            let movement = if selection.select_planned(position, &session.whiteboard) {
                None
            } else if let Some(from) = selection.unit().filter(|&at| session.whiteboard.ghost_at(at))
                && session.hovered_move().is_some() && session.hovered_attack().is_none() {
                Some(Action::Move { from, to: position })
            } else {
                select_move(&mut selection, position, observation, session.legal_actions())
            };
            selected_student = data.lesson.is_some() && selection.unit() == Some(position)
                && observation.units.iter().any(|unit| unit.side == observation.side && unit.can_recruit && unit.position == position);
            let approach = session.hovered_attack().filter(|plan| plan.target == position);
            menu = if let Some(plan) = approach {
                let source = session.whiteboard.source_of(plan.origin);
                let attacker = observation.units.iter().find(|unit| unit.position == source);
                let options = plan.weapons.iter().map(|row| rustnoth_gui::choices::ActionOption {
                    label: attacker.and_then(|unit| data.assets.weapon_name(&unit.type_id, row.choice.weapon))
                        .map_or_else(|| format!("Weapon {}", row.choice.weapon + 1), str::to_owned),
                    action: Action::Attack(row.choice),
                }).collect();
                menu::Menu::new(position, options, |_| session.advancement_choices(source))
            } else if movement.is_some() {
                None
            } else if session.whiteboard.active
                && (selection.unit().is_some() || !session.whiteboard.can_place_at(position)) {
                None
            } else {
                menu::Menu::new(
                    position,
                    options_at(&selection, position, observation, session.legal_actions(), &data.assets, |id| session.recall_option(id)),
                    |from| session.advancement_choices(from),
                )
            };
            if let Some(attack_menu) = menu.as_mut()
                && let Action::Attack(choice) = attack_menu.focused_action()
            {
                let origin = approach.map_or(choice.from, |plan| session.whiteboard.source_of(plan.origin));
                let previews = approach.map_or_else(|| session.attack_previews(choice.from, choice.to), |plan| plan.weapons.clone());
                attack_dialog = render::attack_dialog::AttackDialog::new(observation, origin, previews, &data.assets, &mut art, &data.wesnoth_root);
                if attack_dialog.is_none() { menu = None; }
                None
            } else if session.whiteboard.active {
                if let Some(from) = selection.unit() && session.plan_move(from, position) {
                    selection.clear();
                }
                None
            } else {
                movement
            }
        } else {
            None
        };
        if selected_student && let Some(lesson) = &mut data.lesson && lesson.select_student(&mut session) {
            menu = None;
        }
        if clicked && let Some(selected) = selection.unit()
            && under_mouse == Some(selected) && let Some(lesson) = &mut data.lesson {
            lesson.selected(selected, &mut session);
        }
        if requested == Some(Action::EndTurn) && session.whiteboard.has_ready() {
            session.whiteboard.start_batch(rustnoth_gui::session::whiteboard::AfterMoves::EndTurn);
            planned_action = session.whiteboard.next_batch_action();
            requested = None;
        }
        let mut executing_to = None;
        if let Some(order) = planned_action {
            if let Action::Move { to, .. } = &order.action { executing_to = Some(*to); }
            after_walk = order.after_walk;
            followup_advancement = order.advancement;
            requested = Some(order.action);
        }
        if let Some(Action::Move { from, .. }) = &requested && session.whiteboard.leader_needed(*from) {
            requested = None;
            after_walk = None;
            menu = None;
            session.whiteboard.stop_batch();
            denial_message = Some(locale.game(
                "You cannot move your leader away from the keep with some planned recruits or recalls left."
            ).to_owned());
        }
        if let Some(action) = requested {
            let visible_before = if frame_trace::enabled() && matches!(action, Action::Move { .. }) {
                session.observation().map(frame_trace::visible_tiles)
            } else { None };
            match action {
                Action::Move { .. } => frame_trace::input("move_input"),
                Action::Attack(_) => frame_trace::input("combat_input"),
                Action::EndTurn => frame_trace::input("end_turn_input"),
                _ => {}
            }
            let reselect = match &action {
                Action::Attack(attack) => Some(attack.from),
                _ => None,
            };
            let advancement = if matches!(action, Action::Attack(_)) {
                followup_advancement.as_deref().or_else(|| menu.as_ref().and_then(menu::Menu::preferred_advancement))
            } else { None };
            let weapon_hint = data.lesson.as_ref().and_then(|lesson| lesson.weapon_hint(&session, &action));
            let mut walk = Vec::new();
            let continuing = matches!(board_command, Some(map_menus::Command::ContinueMove(..)));
            let result = match action {
                Action::Move { from, to } if continuing || executing_to.is_some() => {
                    let order = if continuing { MoveOrder::Continue } else { MoveOrder::Planned };
                    session.apply_ordered_move(from, to, order, &mut walk)
                }
                _ => session.apply_recording_walk(action, advancement, Some(&mut walk)),
            };
            match result {
                Ok(_) => {
                    if executing_to.is_some() && (walk.last().copied() != executing_to
                        || session.dialogue().is_some() || session.has_objective_notice()) {
                        session.whiteboard.stop_batch();
                    }
                    if let (Some(before), Some(view)) = (visible_before, session.observation()) {
                        let revealed = view.tiles.iter().filter(|t| t.visible && !before.contains(&t.position)).count();
                        if revealed > 0 { frame_trace::record("revealed_hexes", revealed as i64); }
                    }
                    if let Some(lesson) = &mut data.lesson {
                        lesson.after_player(&mut session, weapon_hint);
                    }
                    if after_walk.as_ref().is_some_and(|(row, _)| walk.last() != Some(&row.choice.from)
                        || session.dialogue().is_some() || session.has_objective_notice()) { after_walk = None; }
                    message = None;
                    menu = None;
                    selection.clear();
                    if let Some(observation) = session.observation() {
                        if let Some(interrupted) = walk.last().and_then(|&at| session.interrupted_move(at)) {
                            art.announce_interrupted_move(interrupted, &data.wesnoth_root, &locale);
                        }
                        if !continuing && let Some(position) = walk.last().copied().or(reselect) {
                            selection.select_own(position, observation);
                        }
                        art.load(observation, &data.assets, &session);
                        art.start_walk(walk, observation, &data.assets);
                    }
                }
                Err(error) => { session.whiteboard.stop_batch(); after_walk = None; message = Some(error.to_string()); menu = None; }
            }
        }
        let draw_controls = |art: &mut render::BoardArt, layout: Option<&BoardLayout>, view: Option<&engine_lite::observation::Observation>, prompt: &str, turn: Option<&str>, enabled: bool| {
            if let (Some(layout), Some(view)) = (layout, view) {
                battle_console::draw_hex_reports(art, layout, view);
                data.labels.draw(art, view, layout);
            }
            if let Some(lesson) = &data.lesson { lesson.draw_labels(art, layout); }
            art.draw_planning_notice();
            if !prompt.is_empty() {
                art.draw_tutorial_print(prompt, &data.wesnoth_root);
            }
            if let Some(label) = turn
                && let Some(bounds) = render::end_turn_button(screen_width(), screen_height(), true) {
                let highlighted = bounds.contains(Vec2::from(mouse_position()))
                    || label == end_label && end_turn::modifier_down() && is_key_down(KeyCode::Space);
                render::draw_turn_button(bounds, highlighted, enabled, art, label);
            }
            if let Some((until, line)) = &recent_chat && get_time() < *until {
                battle_chat::draw_recent(line, art.font.as_ref());
            }
            top_menu.draw(&top_art, art.font.as_ref(), &commands, layout.is_some_and(|l| l.tile_size() == 72.));
        };
        if let Some(fight) = session.take_combat() && camera.layout().is_some() {
            frame_trace::input("animation_begin");
            render::combat_motion::show(fight, &session, &mut camera, &mut art, &data.assets,
                |art, layout| draw_controls(art, layout, session.observation(), &visible_prompt, visible_turn_label, turn_enabled)).await;
            frame_trace::mark("animation_end");
        }
        if clicked && under_mouse.is_some() {
            session.dismiss_enemy_moves(under_mouse);
        } else if follows_pointer && !input_blocked && menu.is_none() && session.dialogue().is_none()
            && !is_mouse_button_pressed(MouseButton::Right) {
            session.hover_enemy_moves(under_mouse, selection.unit().is_some());
        }
        turn_enabled = session.dialogue().is_none();
        visible_turn_label = if session.legal_actions().contains(&Action::EndTurn)
            || session.tutorial_end_turn_denial().is_some()
            || data.lesson.as_ref().is_some_and(|lesson| lesson.end_turn_denial(&session).is_some()) {
            Some(end_label.as_str())
        } else if campaign && (session.next_scenario().is_some() || final_victory) {
            Some(if data.lesson.is_some() || final_victory { end_scenario.as_str() } else { "Continue" })
        } else {
            None
        };
        visible_prompt.clear();
        if session.dialogue().is_none() && let Some(prompt) = data.lesson.as_ref()
            .and_then(|lesson| lesson.prompt(selection.unit().is_some())) {
            visible_prompt.push_str(prompt);
        } else if session.dialogue().is_none() && let Some(print) = session.tutorial_print() {
            visible_prompt = locale.attribute(&data.wesnoth_root, print, "text", "");
        }
        art.linger_color = if art.walk.active() { None } else { session.linger_color(end_report_shown) };
        let last_page = render::draw(
            session.state(),
            session.observation(),
            camera.layout(),
            &mut art,
            render::MovementView {
                session: &session,
                global_time: session.global_time_of_day(),
                route: session.hovered_move(),
                hold_map_hover: camera.dragging(),
                selected: teleport_from.or(selection.unit()),
                actions: session.legal_actions(),
                message: message.as_deref(),
                assets: &data.assets,
                menu: menu.as_ref().filter(|menu| attack_dialog.is_none() && !menu.offers_recruit()),
            },
            |art| {
                draw_controls(art, camera.layout(), session.observation(), &visible_prompt, visible_turn_label, turn_enabled);
                session.dialogue().filter(|_| !briefing_scroll && !art.walk.active())
                    .map(|line| render::draw_dialogue(line, &data.assets, art, dialogue_page))
            },
        );
        // The picker captures the battlefield drawn above as its backdrop.
        if let Some(map_menus::Command::CreateUnit(at)) = board_command {
            if let Some(view) = session.observation()
                && let Some(choice) = recruit_dialog::create(&data, view.side, &mut locale).await
                && session.debug_create(at, &choice)?
            {
                selection.clear();
                if let Some(view) = session.observation() { art.load(view, &data.assets, &session); }
            }
            next_frame().await;
            continue;
        }
        if let Some(destination) = quit {
            if title_screen::confirm_quit(&data.wesnoth_root, &locale).await? {
                return Ok(match destination {
                    quit::Destination::Title => quit_to_title(data.wesnoth_root, data.seed),
                    quit::Destination::Desktop => BoardExit::Quit(ScreenExit::Desktop),
                });
            }
            next_frame().await;
            continue;
        }
        if let Some(dialog) = battle_dialog {
            match battle_dialogs.show(dialog, &data, session.observation(), &mut locale).await {
                Ok(Some(game)) => return Ok(BoardExit::Load(game)),
                Ok(None) => {}
                Err(error) => message = Some(error.to_string()),
            }
            if dialog == title_screen::BattleDialog::Preferences {
                top_art.update_shortcuts(battle_dialogs.displayed_shortcuts());
                art.show_grid = display_preferences::grid()?;
                art.speed = display_preferences::speed::Speed::load()?;
                notify_turn = display_preferences::turn_dialog()?;
                skip_ai = display_preferences::skip_ai_moves()?;
                if matches!(session.state(), engine_lite::fixed_match::MatchState::Playing(_)) {
                    save_victory_replay = campaign && display_preferences::save_replays()?;
                }
            }
            if dialog == title_screen::BattleDialog::Load && let Err(error) = turn_history.refresh(&saves) {
                message = Some(format!("Could not list turn saves: {error}"));
            }
            next_frame().await;
            continue;
        }
        if let Some(at) = rename && let Some(current) = session.renamable_name(at) {
            if let Some(name) = dialog::edit_text::unit_name(&data.wesnoth_root, &locale, art.font.as_ref(), current).await
                && session.rename_unit(at, &name) {
                art.clear_unit_report();
            }
            next_frame().await;
            continue;
        }
        if let Some(target) = describe {
            if let Err(error) = title_screen::show_board_help(&data, session.observation(), Some(target), &mut locale).await {
                message = Some(error.to_string());
            }
            next_frame().await;
            continue;
        }
        if top.command == Some(map_menus::Command::SaveLoadHelp) {
            if let Err(error) = title_screen::show_board_help(&data,session.observation(),Some(title_screen::HelpTarget::SaveLoad),&mut locale).await {
                message=Some(error.to_string());
            }
            next_frame().await;
            continue;
        }
        if let Some(map_menus::Command::GoTurn(mode, round)) = top.command {
            match turn_history.load(round, mode, session.history(), &data.wesnoth_root) {
                Ok(mut loaded) => {
                    if mode == turn_history::Mode::Replay {
                        loaded.0.chat = data.chat;
                        loaded.0.labels.continue_replay_from(data.labels);
                    }
                    return Ok(BoardExit::Load(loaded));
                }
                Err(error) => message=Some(locale.game(&error.to_string()).to_owned()),
            }
            next_frame().await;
            continue;
        }
        if let Some((command, team_only)) = label_action && let Some(view) = session.observation() {
            match command {
                map_menus::Command::LabelSettings => {
                    let names = if players == Players::HotSeat { data.turn_names.as_slice() } else { &[] };
                    data.labels.settings(view, &data.wesnoth_root, &mut locale, &art, names).await;
                }
                map_menus::Command::SetLabel(at) => {
                    let current = data.labels.text(at, view);
                    if let Some((text, team)) = dialog::edit_text::map_label(&data.wesnoth_root, &locale, art.font.as_ref(), current, team_only).await {
                        data.labels.place(at, view, team, text, art.label_side_color(view.side), session.history().len());
                    }
                }
                map_menus::Command::ClearLabels => {
                    if end_turn::confirm_titled(&data.wesnoth_root, &locale, locale.game("Clear Labels"),
                        "Are you sure you want to clear map labels?").await {
                        data.labels.clear(view.side, session.history().len());
                    }
                }
                _ => unreachable!(),
            }
            next_frame().await;
            continue;
        }
        let mut console_save = None;
        if top.command == Some(map_menus::Command::EnterCommand) {
            use battle_console::Reply;
            let prompt = locale.game("prompt^Command:").trim_start_matches("prompt^");
            let Some(line) = battle_chat::read_line(&data.wesnoth_root, &locale, art.font.as_ref(), prompt).await else {
                continue;
            };
            match battle_console::dispatch(&line, &locale) {
                reply @ (Reply::Text(_) | Reply::Whiteboard) => {
                    let text = if let Reply::Text(text) = reply { text } else {
                        session.whiteboard.active = !session.whiteboard.active;
                        art.announce_planning(session.whiteboard.active, &data.wesnoth_root, &locale);
                        menu = None;
                        let notice = if session.whiteboard.active {
                            "Planning mode activated!"
                        } else {
                            "Planning mode deactivated!"
                        };
                        format!("<whiteboard> {}", locale.game(notice))
                    };
                    recent_chat = Some((get_time()+8., battle_chat::label(&data.wesnoth_root, &locale, art.font.as_ref(),
                        &text, 16, [255;3], render::board_viewport().width-12.)));
                }
                Reply::Clear => recent_chat = None,
                reply @ (Reply::Coordinates | Reply::TerrainCodes) => {
                    let labels = art.hex_reports.get_or_insert_with(|| editor::HexLabels::battle(&data.wesnoth_root));
                    if reply == Reply::Coordinates { labels.coordinates = !labels.coordinates; }
                    else { labels.terrain = !labels.terrain; }
                }
                Reply::Quit => return Ok(quit_to_title(data.wesnoth_root, data.seed)),
                Reply::Save { name, quit } => console_save = Some((name, quit)),
            }
            if console_save.is_none() { continue; }
        }
        if save || console_save.is_some() {
            let title = locale.game(if replay { "Save Replay" } else { "Save Game" });
            let default_name = if replay { save_dialog::replay_name(&data.title, locale.game("replay")) } else { data.title.clone() };
            let quit_after_save = console_save.as_ref().is_some_and(|(_, quit)| *quit);
            let name = match console_save {
                Some((name, _)) if name.is_empty() => Some(match session.state() {
                    engine_lite::fixed_match::MatchState::Playing(turn) => format!("{} {} {}", data.title, locale.game("Turn"), turn.round),
                    _ => default_name,
                }),
                Some((name, _)) => Some(name),
                None => save_dialog::name(&data.wesnoth_root, title, &default_name).await,
            };
            if let Some(name) = name {
                message = Some(match saved_game::directory().and_then(|base| if replay {
                    saved_game::save_replay(&base, &name, &data, players, saved_map.as_deref(), session.history(), opening_roster.as_ref())
                } else {
                    saved_game::save_with_redo(&base, &name, &data, players, saved_map.as_deref(), session.history(), session.redo_moves(), camera.checkpoint(), selection.unit(),
                        browser.zip(opening_roster.as_ref()).map(|(b,r)| saved_game::CampaignSave::Checkpoint(b,r,session.tutorial_hint())))
                }) {
                    Ok(()) if quit_after_save => return Ok(quit_to_title(data.wesnoth_root, data.seed)),
                    Ok(()) => format!("Saved {name}"),
                    Err(e) => format!("Save failed: {e}"),
                });
            }
            next_frame().await;
            continue;
        }
        if top.command == Some(map_menus::Command::Statistics)
            && let (Some(stats), Some(view)) = (session.statistics(), session.observation())
        {
            let previous = carryover.as_deref().or(replay_route.as_ref())
                .map(|route| session.prior_statistics(route)).unwrap_or_default();
            if let Err(error) = statistics::show(&data, stats, view.side, previous, &mut locale, &art).await {
                message = Some(error.to_string());
            }
            next_frame().await;
            continue;
        }
        if top.command == Some(map_menus::Command::Speak) && let Some(view) = session.observation() {
            if let Some(text) = battle_chat::read_line(&data.wesnoth_root, &locale, art.font.as_ref(), locale.game("Message:")).await {
                let speaker = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default();
                let line = data.chat.send(session.history().len(), view.side, speaker, text);
                recent_chat = Some((get_time()+8., battle_chat::label(&data.wesnoth_root, &locale, art.font.as_ref(), &line.display(), 16, [255;3], render::board_viewport().width-12.)));
            }
            continue;
        }
        if top.command == Some(map_menus::Command::ChatLog) {
            data.chat.show(&data.wesnoth_root, &locale, art.font.as_ref(), usize::MAX).await?;
            continue;
        }
        if top.command == Some(map_menus::Command::SaveMap) && let Some(map) = session.export_map() {
            match save_map::show(&data.wesnoth_root, &locale, art.font.as_ref(), &map).await {
                Ok(true) => turn_notice::over_board(&data.wesnoth_root, art.font.as_ref(), locale.game("Map saved.")).await,
                Ok(false) => {},
                Err(error) => message = Some(locale.game("Could not save the map: $msg").replace("$msg", &error.to_string())),
            }
            continue;
        }
        if top.command == Some(map_menus::Command::StatusTable) && let Some(view) = session.observation() {
            match status_table::show(&data, &session, view, players, &locale, &art).await {
                Ok(Some(at)) => camera.center_world([at.x as f32 * 0.75 + 0.5, at.y as f32 + at.x.rem_euclid(2) as f32 * 0.5 + 0.5]),
                Ok(None) => {}
                Err(error) => message = Some(error.to_string()),
            }
            next_frame().await;
            continue;
        }
        if unit_list && let Some(view) = session.observation() {
            if let Some(at) = unit_list::show(&data, &session, view, selection.unit()).await {
                selection.select_own(at, view);
                camera.center_world([at.x as f32 * 0.75 + 0.5, at.y as f32 + at.x.rem_euclid(2) as f32 * 0.5 + 0.5]);
                menu = None;
            }
            next_frame().await;
            continue;
        }
        if show_objectives {
            let contents = if auto_objectives { session.objectives().cloned() } else { session.evaluate_objectives() };
            render::objectives::show(contents.as_ref(), &data.default_objectives, &data.title, &locale, &mut art, &data.wesnoth_root).await;
            session.acknowledge_objectives();
            continue;
        }
        if let Some(window) = attack_dialog && let Some(choices) = menu.as_mut() {
            confirmed_action = window.choose(choices, &data.assets).await;
            if session.whiteboard.active {
                if let Some(Action::Attack(choice)) = confirmed_action.take()
                    && session.plan_attack(choice, choices.preferred_advancement().map(str::to_owned)) {
                    selection.clear();
                }
            } else if let Some(Action::Attack(choice)) = confirmed_action.as_ref()
                && let Some(plan) = session.hovered_attack().filter(|plan| plan.origin != plan.staging)
                && let Some(preview) = plan.weapons.iter().find(|row| row.choice == *choice) {
                after_walk = Some((preview.clone(), choices.preferred_advancement().map(str::to_owned)));
                confirmed_action = Some(Action::Move { from: plan.origin, to: plan.staging });
            }
            if confirmed_action.is_none() { menu = None; }
            next_frame().await;
            continue;
        }
        if let Some(reason) = denial_message {
            turn_notice::over_board(&data.wesnoth_root, art.font.as_ref(), &reason).await;
            continue;
        }
        if let Some(prompt) = end_prompt {
            confirmed_end_turn = end_turn::confirm(&data.wesnoth_root, &locale, prompt).await;
            next_frame().await;
            continue;
        }
        if menu.as_ref().is_some_and(menu::Menu::offers_recruit)
            && let Some(view) = session.observation()
            && let Some(choices) = menu.take()
        {
            let side = view.side;
            match recruit_dialog::show(&data, choices.options(), side).await {
                recruit_dialog::Result::Recruit(Action::Recruit { ref unit_type, .. })
                    if !session.can_pay_recruit(unit_type) => {
                    let reason = locale.game("At this point in your plan, you will not have enough gold to recruit this unit.");
                    turn_notice::over_board(&data.wesnoth_root, art.font.as_ref(), reason).await;
                }
                recruit_dialog::Result::Recruit(action) if session.whiteboard.active => {
                    if session.plan_recruit(action) {
                        selection.clear();
                        art.load_placements(&session.whiteboard, side, &data.assets);
                    }
                }
                recruit_dialog::Result::Recruit(action) => confirmed_action = Some(action),
                recruit_dialog::Result::Recall => menu = choices.into_recall(),
                recruit_dialog::Result::Cancel => {}
            }
        }
        if let Some(last_page) = last_page {
            if dialogue_open && (is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::Space)
                || is_key_pressed(KeyCode::Escape) || is_mouse_button_pressed(MouseButton::Left))
            {
                if last_page { session.dismiss_dialogue(); dialogue_page = 0; }
                else { dialogue_page += 1; }
            }
        }
        if session.dialogue().is_none() && !matches!(session.state(), engine_lite::fixed_match::MatchState::Playing(_))
            && std::mem::take(&mut save_victory_replay) && session.save_victory_replay()
            && let Some(roster) = opening_roster.as_ref() {
            let result = saved_game::directory().and_then(|base| saved_game::save_replay(
                &base, &format!("{} replay",data.title), &data, players, saved_map.as_deref(),
                session.history(), Some(roster)));
            if let Err(e) = result { replay_viewer::save_error(&data.wesnoth_root, &e).await; }
        }
        if !end_report_shown && !dialogue_open && session.dialogue().is_none() && session.show_end_report() {
            end_report_shown = true;
            if scenario_report::show(&data.wesnoth_root,&session,campaign).await {
                if let Some(route) = carryover.as_deref_mut() { session.store_campaign_survivors(route); }
                return Ok(BoardExit::Finished(if campaign { session.next_scenario().map(|id| (id.to_owned(), session.save_next_scenario_start())) } else { None }));
            }
        }
        next_frame().await;
    }
}

fn pointer_previews_follow(dragging: bool, clicked: bool) -> bool {
    // Track the settled pointer after a pan or the target of a deliberate click.
    !dragging || clicked
}

fn select_move(
    selection: &mut Selection,
    position: Hex,
    observation: &Observation,
    legal_actions: &[Action],
) -> Option<Action> {
    if selection.select_own(position, observation) {
        return None;
    }
    selection
        .actions_at(position, legal_actions)
        .find(|action| matches!(action, Action::Move { .. }))
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_lite::observation::ObservedUnit;

    #[test]
    fn drag_suspends_passive_previews_only_until_release() {
        assert!(pointer_previews_follow(false, false));
        assert!(!pointer_previews_follow(true, false));
        assert!(pointer_previews_follow(true, true));
        assert!(pointer_previews_follow(false, true));
    }

    #[test]
    fn textured_batches_fit_the_largest_board_primitive_without_reserving_a_full_mesh() {
        let config = sprite_batches(Conf::default(), false);
        // A filled circle emits a 20-triangle fan in macroquad.
        assert!(config.draw_call_vertex_capacity >= 22 && config.draw_call_index_capacity >= 60);
        let bytes = config.draw_call_vertex_capacity * size_of::<Vertex>()
            + config.draw_call_index_capacity * size_of::<u16>();
        assert!(bytes <= 16 * 1024, "{bytes} bytes for each texture change");
    }

    #[test]
    fn uncapped_launch_preserves_the_existing_arguments_and_disables_vertical_sync() {
        let launch: Vec<OsString> = ["--wesnoth-root", "stock"].map(OsString::from).to_vec();
        let (ordinary, uncapped) = launch_arguments(launch.clone());
        assert_eq!(ordinary, launch);
        assert!(!uncapped);
        assert_eq!(sprite_batches(Conf::default(), uncapped).miniquad_conf.platform.swap_interval, None);

        let mut input = vec![OsString::from("--uncapped")];
        input.extend(launch.clone());
        let (arguments, uncapped) = launch_arguments(input);
        assert_eq!(arguments, launch);
        assert_eq!(sprite_batches(Conf::default(), uncapped).miniquad_conf.platform.swap_interval, Some(0));
    }

    #[test]
    fn defaults_to_the_sibling_asset_checkout_and_accepts_an_override() {
        let args = ["map.cfg", "core.cfg", "5489"].map(OsString::from);
        let defaults = Options::parse(&args).unwrap();
        assert_eq!(defaults.wesnoth_root, PathBuf::from("../wesnoth_src"));
        assert_eq!(defaults.seed, 5489);
        let args = ["map.cfg", "core.cfg", "0", "--wesnoth-root", "Local Wesnoth"].map(OsString::from);
        let custom = Options::parse(&args).unwrap();
        assert_eq!(custom.wesnoth_root, PathBuf::from("Local Wesnoth"));
        assert_eq!(custom.seed, 0);
        let args = ["--skirmish", "core.cfg", "3"].map(OsString::from);
        assert_eq!(Options::parse(&args).unwrap().source, Source::Skirmish);
        let args = ["--campaign", "story.cfg", "maps", "core.cfg", "3", "--wesnoth-root", "game"].map(OsString::from);
        assert_eq!(Options::parse(&args).unwrap(), Options {
            source: Source::Campaign { file: "story.cfg".into(), maps: "maps".into() },
            core: "core.cfg".into(), seed: 3, wesnoth_root: "game".into(),
        });
    }

    #[test]
    fn a_map_click_moves_only_a_selected_own_unit_to_a_legal_target() {
        let start = Hex { x: 0, y: 0 };
        let destination = Hex { x: 1, y: 0 };
        let observation = Observation {
            side: 1,
            allied_sides: vec![1],
            gold: Some(10),
            width: 3,
            height: 2,
            tiles: Vec::new(),
            units: vec![ObservedUnit {
                facing: None,
                can_recruit: false, emits_zoc: true,
                max_hitpoints: 33, full_action_points: Some(true),
                position: start, side: 1, type_id: "Bowman".into(),
                experience: 0, max_experience: 35,
                hitpoints: 33, moves_left: Some(5), attacks_left: Some(1),
                poisoned: false, slowed: false,
                petrified: false,
            }],
        };
        let action = Action::Move { from: start, to: destination };
        let legal = [action.clone(), Action::EndTurn];
        let mut selection = Selection::default();
        assert_eq!(select_move(&mut selection, destination, &observation, &legal), None);
        assert_eq!(select_move(&mut selection, start, &observation, &legal), None);
        assert_eq!(selection.unit(), Some(start));
        assert_eq!(select_move(&mut selection, Hex { x: 2, y: 0 }, &observation, &legal), None);
        assert_eq!(select_move(&mut selection, destination, &observation, &legal), Some(action));
    }
}
