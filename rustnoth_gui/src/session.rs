mod action_hints;
mod enemy_moves;
#[cfg(test)]
mod scenario_menu_tests;
mod undo;
pub mod whiteboard;
pub mod replay_audit;

pub use action_hints::ActionHints;

use engine_lite::{
    fixed_match::{Action, FixedMatch, MatchError, MatchState, RecallInfo, walk::{InterruptedMove, MoveOrder}},
    hex::Hex,
    observation::Observation,
    opponent::attack_or_approach,
    scenario_sides::SideController,
};
use std::cell::{Ref, RefCell};

#[cfg(test)]
std::thread_local! {
    static REFRESH_DECISIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Players {
    HotSeat,
    VersusComputer,
    Campaign,
}

impl Players {
    fn controller(self, game: &FixedMatch<'_>, side: usize) -> SideController {
        match self {
            Self::HotSeat => SideController::Human,
            Self::VersusComputer if side == 1 => SideController::Human,
            Self::VersusComputer => SideController::Ai,
            Self::Campaign => game.side_controllers().nth(side - 1).expect("active match side"),
        }
    }

    fn viewing_side(self, game: &FixedMatch<'_>, side: usize) -> Option<usize> {
        match self {
            Self::HotSeat => Some(side),
            Self::VersusComputer => Some(1),
            Self::Campaign => {
                // play_controller::find_viewing_side starts at the active side and wraps.
                let roster = game.side_controllers().enumerate();
                roster.clone().skip(side - 1).chain(roster.take(side - 1))
                    .find(|(_, controller)| *controller == SideController::Human)
                    .map(|(index, _)| index + 1)
            }
        }
    }
}

struct PendingLine {
    line: engine_lite::fixed_match::dialogue::DialogueLine,
    record_dismissal: bool,
    hint_after: Option<String>,
}


/// Current human view and the next command for a computer-controlled side.
pub struct Session<'rules> {
    game: FixedMatch<'rules>,
    animate_combat: bool,
    live_command_seed: Option<fn() -> u32>,
    seed_moves_and_recruits: bool,
    last_combat: Option<engine_lite::fixed_match::combat_display::VisibleCombat>,
    dialogue: std::collections::VecDeque<PendingLine>,
    tutorial_hint: String,
    tutorial_undo: Option<(usize, Hex, engine_lite::wml::Value)>,
    players: Players,
    history: Vec<crate::save_replay::Event>,
    redo: undo::Redo,
    economy: Option<engine_lite::income::EconomyReport>,
    attack_cursor: crate::attack_route::Cursor,
    enemy_moves: enemy_moves::Display,
    pub whiteboard: whiteboard::Whiteboard,
    hovered_move: Option<(Hex, Hex, bool)>,
    route: Option<engine_lite::fixed_match::move_preview::MovePreview>,
    computer_action: Option<Action>,
    observation: Option<Observation>,
    legal_actions: Vec<Action>,
    empty_recall_sites: Option<std::collections::BTreeSet<Hex>>,
    action_hints: RefCell<ActionHints>,
}

impl<'rules> Session<'rules> {
    pub fn new(game: FixedMatch<'rules>) -> Self {
        Self::with_players(game, Players::HotSeat)
    }

    pub fn with_players(mut game: FixedMatch<'rules>, players: Players) -> Self {
        game.enable_statistics();
        let mut session = Self {
            economy: None, tutorial_hint: String::new(), tutorial_undo: None,
            animate_combat: false, live_command_seed: None, seed_moves_and_recruits: false, last_combat: None,
            enemy_moves: Default::default(),
            redo: Default::default(),
            whiteboard: Default::default(),
            attack_cursor: Default::default(), hovered_move: None, route: None,
            dialogue: Default::default(), game, players, history: Vec::new(), observation: None, legal_actions: Vec::new(), computer_action: None,
            action_hints: RefCell::default(),
            empty_recall_sites: None,
        };
        session.refresh();
        session
    }

    fn refresh(&mut self) {
        self.attack_cursor = Default::default();
        self.clear_enemy_moves();
        self.hovered_move = None;
        self.route = None;
        self.computer_action = None;
        self.legal_actions.clear();
        self.empty_recall_sites = None;
        self.action_hints.get_mut().invalidate();
        match self.game.state() {
            MatchState::Playing(turn) => {
                let controller = self.players.controller(&self.game, turn.side);
                if controller == SideController::Human {
                    let (view, mut actions) = self.playing_decision();
                    if self.game.tutorial_end_turn_denial().is_some() {
                        actions.retain(|action| *action != Action::EndTurn);
                    }
                    self.empty_recall_sites = self.game.empty_recall_sites(&view);
                    self.observation = Some(view);
                    self.legal_actions = actions;
                } else {
                    self.computer_action = Some(if controller == SideController::Ai {
                        let (view, mut actions) = self.playing_decision();
                        if self.players == Players::Campaign {
                            self.game.restrict_guardian_moves(&view, &mut actions);
                        }
                        computer_choice(&view, &actions)
                    } else {
                        Action::EndTurn
                    });
                    self.observation = self.players.viewing_side(&self.game, turn.side)
                        .and_then(|viewer| self.game.observation_for(viewer));
                }
            }
            _ => {
                let last_side = self.observation.as_ref().map_or(1, |view| view.side);
                self.observation = self.players.viewing_side(&self.game, last_side)
                    .and_then(|viewer| self.game.observation_for(viewer));
            }
        }
        self.economy = self.observation.as_ref().and_then(|view| self.game.economy_for(view));
        self.whiteboard.refresh(&self.game, &self.legal_actions);
        if let Some(viewer) = self.observation.as_ref().map(|view| view.side) {
            self.collect_presentation(viewer, true);
        }
    }

    fn playing_decision(&self) -> (Observation, Vec<Action>) {
        #[cfg(test)]
        REFRESH_DECISIONS.set(REFRESH_DECISIONS.get() + 1);
        self.game.decision().expect("playing side")
    }

    fn collect_presentation(&mut self, viewer: usize, record_dismissal: bool) {
        use engine_lite::fixed_match::dialogue::Presentation;
        for item in self.game.take_presentation(viewer) {
            match item {
                Presentation::Dialogue(line) => self.dialogue.push_back(PendingLine { line, record_dismissal, hint_after: None }),
                Presentation::TutorialHint(hint) => self.set_tutorial_hint(&hint),
            }
        }
    }

    pub fn dialogue(&self) -> Option<&engine_lite::fixed_match::dialogue::DialogueLine> {
        self.dialogue.front().map(|pending| &pending.line)
    }

    pub fn economy(&self) -> Option<engine_lite::income::EconomyReport> { self.economy }

    pub fn side_status(&self) -> Vec<engine_lite::fixed_match::status_table::SideStatus> {
        self.observation().map(|v| self.game.status_table(v, |side| self.players.controller(&self.game, side)))
            .unwrap_or_default()
    }

    pub fn statistics(&self) -> Option<&engine_lite::fixed_match::statistics::SideStatistics> {
        self.game.statistics(self.observation()?.side)
    }

    pub fn prior_statistics<'a>(&self, route: &'a engine_lite::fixed_match::carryover::CampaignCarryover)
        -> Vec<(&'a str, &'a engine_lite::fixed_match::statistics::SideStatistics)>
    {
        let Some(view) = self.observation() else { return Vec::new() };
        self.game.prior_statistics(route, view.side)
    }

    pub fn history(&self) -> &[crate::save_replay::Event] { &self.history }

    pub fn has_unused_unit(&self, unmoved_only: bool) -> bool {
        self.observation().is_some_and(|view| {
            self.game.has_unused_unit(view, unmoved_only, |at| self.whiteboard.has_order_for(at))
        })
    }

    pub fn dismiss_dialogue(&mut self) {
        if let Some(pending) = self.dialogue.pop_front() {
            if pending.record_dismissal { self.history.push(crate::save_replay::Event::Dismiss); }
            if let Some(hint) = pending.hint_after { self.tutorial_hint = hint; }
        }
    }

    /// Manual tutorial saves are made on the map after local lesson dialogue closes.
    /// Only scenario-generated dismissals have a corresponding replay event.
    pub fn dismiss_local_dialogue(&mut self) {
        while self.dialogue.front().is_some_and(|pending| !pending.record_dismissal) {
            self.dismiss_dialogue();
        }
    }

    /// Battle Training's hint_message Lua action replaces an unlimited floating label.
    pub fn set_tutorial_hint(&mut self, cfg: &engine_lite::wml::Node) {
        let text = match cfg.attribute("message") {
            Some(body) if !matches!(cfg.attribute("remove"), Some("yes" | "true" | "on" | "1")) =>
                match cfg.attribute("caption").filter(|caption| !caption.is_empty()) {
                    Some(caption) => format!("<b><big>{caption}</big></b>\n{body}"),
                    None => body.to_owned(),
                },
            _ => String::new(),
        };
        if let Some(pending) = self.dialogue.back_mut() { pending.hint_after = Some(text); }
        else { self.tutorial_hint = text; }
    }

    pub fn tutorial_hint(&self) -> &str { &self.tutorial_hint }

    pub fn restore_tutorial_hint(&mut self, previous: &Self) {
        self.tutorial_hint.clone_from(&previous.tutorial_hint);
    }

    pub fn tutorial_print(&self) -> Option<&engine_lite::wml::Node> { self.game.tutorial_print() }

    pub fn can_undo_tutorial_move(&self) -> bool { self.tutorial_undo.is_some() }

    pub fn undo_tutorial_move(&mut self, restart: impl FnOnce() -> Result<Self, Box<dyn std::error::Error>>)
        -> Result<Option<Hex>, Box<dyn std::error::Error>> {
        let Some((prefix, from, text)) = &self.tutorial_undo else { return Ok(None) };
        let mut restored = restart()?;
        for command in &self.history[..*prefix] { command.apply(&mut restored)?; }
        // Consecutive wrong moves can leave a different prompt at this point in the replay.
        if restored.tutorial_print().and_then(|p| p.attributes.get("text")) != Some(text) {
            restored.restore_tutorial_print(text);
        }
        let from = *from;
        *self = restored;
        Ok(Some(from))
    }

    pub(crate) fn restore_tutorial_print(&mut self, text: &engine_lite::wml::Value) {
        self.game.restore_tutorial_print(text.clone());
        self.history.push(crate::save_replay::Event::TutorialUndoPrint(text.clone()));
    }

    pub fn tutorial_end_turn_denial(&self) -> Option<&engine_lite::wml::Node> {
        self.game.tutorial_end_turn_denial()
    }

    pub fn present_message(&mut self, config: &engine_lite::wml::Node) {
        if let Some(view) = &self.observation {
            self.game.present_message(config);
            // These local instructions are produced by the UI. Replaying a move or
            // undoing it only regenerates the referee's own scenario messages.
            self.collect_presentation(view.side, false);
        }
    }

    /// Enabled by the live board after replaying any saved commands.
    pub fn enable_combat_playback(&mut self) {
        self.animate_combat = true;
    }

    pub fn take_combat(&mut self) -> Option<engine_lite::fixed_match::combat_display::VisibleCombat> {
        self.last_combat.take()
    }

    pub fn enable_fresh_command_seeds(&mut self) {
        self.seed_moves_and_recruits = true;
        // Each RandomState uses fresh hash keys and requires no GUI/global PRNG state.
        self.live_command_seed = Some(|| {
            use std::hash::{BuildHasher, Hasher, RandomState};
            RandomState::new().build_hasher().finish() as u32
        });
    }

    /// Retain the attack-only mode used by existing library callers.
    pub fn enable_fresh_attack_seeds(&mut self) {
        self.enable_fresh_command_seeds();
        self.seed_moves_and_recruits = false;
    }

    fn live_seed(&self, action: Option<&Action>) -> Option<u32> {
        match (action, self.live_command_seed) {
            (Some(Action::Attack(_)), Some(next)) => Some(next()),
            (Some(Action::Recruit { .. } | Action::Move { .. }), Some(next)) if self.seed_moves_and_recruits => Some(next()),
            _ => None,
        }
    }

    fn commit(&mut self, action: Action, advancement: Option<&str>, seed: Option<u32>) -> Result<MatchState, MatchError> {
        self.last_combat = None;
        let Action::Attack(choice) = action else {
            return self.game.with_command_seed(seed, |game| game.step(action));
        };
        let viewer = self.observation.as_ref().filter(|_| self.animate_combat).map(|view| view.side);
        let (state, fight) = self.game.attack_with_action_seed(choice, advancement, viewer, seed)?;
        self.last_combat = fight;
        Ok(state)
    }

    /// Apply at most one computer command per desktop frame.
    pub fn play_computer_action(&mut self) -> Result<bool, MatchError> {
        self.play_computer_recording_walk(None)
    }

    pub fn play_computer_recording_walk(&mut self, display: Option<&mut Option<engine_lite::fixed_match::walk::VisibleWalk>>)
        -> Result<bool, MatchError> {
        let seed = self.live_seed(self.computer_action.as_ref());
        self.play_computer_display(seed, display).map(|action| action.is_some())
    }

    pub(crate) fn play_computer_with_seed(&mut self, seed: Option<u32>) -> Result<bool, MatchError> {
        self.play_computer_display(seed, None).map(|action| action.is_some())
    }

    fn play_computer_display(&mut self, seed: Option<u32>,
        display: Option<&mut Option<engine_lite::fixed_match::walk::VisibleWalk>>) -> Result<Option<Action>, MatchError> {
        if self.dialogue().is_some() { return Ok(None); }
        let Some(mut action) = self.computer_action.take() else { return Ok(None) };
        let result = match (&action, display, &self.observation) {
            (Action::Move { from, to }, Some(walk), Some(view)) =>
                self.game.with_command_seed(seed, |game| game.move_for_viewer(*from, *to, view.side, walk)),
            _ => self.commit(action.clone(), None, seed),
        };
        match result {
            Ok(_) => {}
            // A castle hex offered through fog can turn out to be occupied.
            Err(MatchError::InvalidRecruit) if matches!(action, Action::Recruit { .. }) => {
                self.game.step(Action::EndTurn)?;
                action = Action::EndTurn;
            }
            Err(error) => return Err(error),
        }
        self.refresh();
        // A hidden occupant can block a teleport without revealing its location.
        if matches!(action, Action::Move { .. }) && self.computer_action.as_ref() == Some(&action) {
            self.computer_action = Some(Action::EndTurn);
        }
        self.history.push(crate::save_replay::Event::Computer(seed));
        self.redo = Default::default();
        self.tutorial_undo = None;
        let _ = self.game.take_tutorial_undo_print();
        Ok(Some(action))
    }

    pub fn store_campaign_survivors(&self, route: &mut engine_lite::fixed_match::carryover::CampaignCarryover) {
        self.game.store_campaign_survivors(route);
    }

    pub fn store_campaign_gold(&self, gold: &mut engine_lite::fixed_match::carryover::CampaignGold) {
        self.game.store_campaign_gold(gold);
    }

    pub fn show_end_report(&self) -> bool { self.game.show_end_report() }

    pub fn playing_side(&self) -> usize { self.game.playing_side() }

    pub fn linger_color(&self, end_report_shown: bool) -> Option<[i32; 3]> {
        if self.dialogue().is_some() || self.show_end_report() && !end_report_shown {
            return None;
        }
        Some(self.game.linger_time()?.color)
    }
    pub fn save_victory_replay(&self) -> bool { self.game.save_victory_replay() }
    pub fn save_next_scenario_start(&self) -> bool { self.game.save_next_scenario_start() }

    pub fn retained_gold(&self) -> Option<i64> {
        self.game.retained_gold(self.observation.as_ref()?.side)
    }

    pub fn next_scenario(&self) -> Option<&str> {
        self.game.next_scenario_after_victory()
    }

    pub fn human_won(&self) -> bool { self.game.human_won() }

    pub fn final_victory_ready(&self, report_shown: bool) -> bool {
        self.human_won() && self.next_scenario().is_none() && self.dialogue().is_none()
            && (report_shown || !self.show_end_report())
    }

    pub fn state(&self) -> MatchState {
        self.game.state()
    }

    pub fn time_report(&self, hex: Option<Hex>) -> Option<engine_lite::fixed_match::TimeReport<'_>> {
        self.game.time_report(self.observation.as_ref()?.side, hex)
    }

    pub fn global_time_of_day(&self) -> Option<&engine_lite::time_of_day::TimeOfDay> {
        self.game.global_time_of_day()
    }

    pub fn scenario_menu(&self, at: Hex) -> Vec<(usize, &str, &engine_lite::wml::Value, &str)> {
        if self.computer_action.is_some() || self.dialogue().is_some() { return Vec::new(); }
        self.observation().map_or_else(Vec::new, |view| self.game.scenario_menu(view, at))
    }

    pub fn activate_scenario_menu(&mut self, at: Hex, id: &str) -> Result<(), MatchError> {
        if self.computer_action.is_some() || self.dialogue().is_some() {
            return Err(MatchError::ActionUnavailable);
        }
        self.game.execute_scenario_menu(id, at)?;
        self.history.push(crate::save_replay::Event::ScenarioMenu(at, id.into()));
        self.redo = Default::default();
        self.tutorial_undo = None;
        self.refresh();
        Ok(())
    }

    pub fn observation(&self) -> Option<&Observation> {
        self.observation.as_ref()
    }

    pub fn objectives(&self) -> Option<&engine_lite::scenario_sides::ScenarioObjectives> {
        self.game.objectives_for(self.observation.as_ref()?.side)
    }

    pub fn has_objective_notice(&self) -> bool {
        self.dialogue.is_empty() && !self.legal_actions.is_empty()
            && self.observation.as_ref().is_some_and(|view| self.game.objectives_changed(view.side))
    }

    pub fn has_authored_objectives(&self) -> bool {
        self.observation.as_ref().is_some_and(|view| self.game.has_authored_objectives(view.side))
    }

    pub fn evaluate_objectives(&self) -> Option<engine_lite::scenario_sides::ScenarioObjectives> {
        self.game.evaluate_objectives_for(self.observation.as_ref()?.side)
    }

    pub fn acknowledge_objectives(&mut self) -> bool {
        if !self.has_objective_notice() { return false; }
        let side = self.observation.as_ref().expect("pending objectives have a viewer").side;
        self.game.acknowledge_objectives(side);
        self.history.push(crate::save_replay::Event::ObjectivesSeen);
        true
    }

    pub fn shroud_updates_delayed(&self) -> Option<bool> {
        if self.has_computer_action() || self.dialogue().is_some() { return None; }
        self.game.shroud_updates_delayed()
    }

    pub fn toggle_shroud_updates(&mut self) -> bool {
        if self.shroud_updates_delayed().is_none() || !self.game.toggle_shroud_updates() { return false; }
        self.history.push(crate::save_replay::Event::ToggleShroudUpdates);
        self.refresh();
        true
    }

    pub fn update_shroud_now(&mut self) -> bool {
        if self.shroud_updates_delayed() != Some(true) || !self.game.update_shroud_now() { return false; }
        self.history.push(crate::save_replay::Event::UpdateShroudNow);
        self.refresh();
        true
    }

    pub fn known_border(&self) -> engine_lite::map::KnownBorder<'_> {
        self.observation.as_ref().map(|view| self.game.known_border(view.side)).unwrap_or_default()
    }

    pub fn export_map(&self) -> Option<String> {
        self.observation.as_ref().map(|view| self.game.export_map(view))
    }

    pub fn map_item_images(&self) -> Vec<(Hex, &str)> {
        self.observation.as_ref().map(|view| self.game.map_item_images(view.side)).unwrap_or_default()
    }

    pub fn legal_actions(&self) -> &[Action] {
        &self.legal_actions
    }

    pub fn has_computer_action(&self) -> bool {
        self.dialogue().is_none() && self.computer_action.is_some()
    }

    pub fn action_hints(&self, selected: Option<Hex>) -> Ref<'_, ActionHints> {
        if !self.action_hints.borrow().is_current(selected) {
            let mut extra = Vec::new();
            if let Some(from) = selected && let Some(position) = self.planned_position(from) {
                extra.extend(self.game.followup_destinations(position).into_iter()
                    .filter(|&to| self.whiteboard.available_for_followup(position, to))
                    .map(|to| Action::Move { from, to }));
            }
            self.action_hints.borrow_mut().update(selected, self.legal_actions.iter().chain(&extra));
        }
        self.action_hints.borrow()
    }

    fn planned_position(&self, from: Hex) -> Option<engine_lite::fixed_match::move_preview::PlannedPosition> {
        if !self.whiteboard.ghost_at(from) { return None; }
        self.whiteboard.projected(&self.game, from)
    }

    pub fn track_pointer(&mut self, endpoints: Option<(Hex, Hex)>, allow_move_attack: bool) {
        let position = endpoints.and_then(|(from, _)| self.planned_position(from));
        self.attack_cursor.update(endpoints, allow_move_attack, self.observation.as_ref(), &self.legal_actions, &self.game, position);
        let route = self.hovered_attack().map(|plan| (plan.origin, plan.staging)).or(endpoints);
        self.track_hovered_move(route);
    }

    pub fn hovered_attack(&self) -> Option<&crate::attack_route::AttackRoute> {
        self.attack_cursor.attack.as_ref()
    }

    pub fn track_hovered_move(&mut self, endpoints: Option<(Hex, Hex)>) {
        let key = endpoints.map(|(from, to)| (from, to, self.whiteboard.active));
        if self.hovered_move == key { return; }
        self.hovered_move = key;
        self.route = key.and_then(|(from, to, planning)| {
            if let Some(position) = self.planned_position(from) {
                if !self.whiteboard.available_for_followup(position, to) { return None; }
                return self.game.followup_preview(position, to);
            }
            if self.legal_actions.contains(&Action::Move { from, to }) {
                self.game.move_preview(from, to)
            } else if planning && !self.legal_actions.is_empty() {
                self.game.planning_preview(from, to)
            } else {
                None
            }
        });
    }

    pub fn hovered_move(&self) -> Option<&engine_lite::fixed_match::move_preview::MovePreview> {
        self.route.as_ref()
    }

    pub fn unit_report(&self, position: Hex, pointer: Hex) -> Option<engine_lite::fixed_match::unit_report::UnitReport> {
        self.game.unit_report(self.observation.as_ref()?.side, position, pointer)
    }

    fn rename_side(&self) -> Option<usize> {
        let view = self.observation.as_ref()?;
        (self.computer_action.is_none() && self.players.controller(&self.game, view.side) == SideController::Human)
            .then_some(view.side)
    }

    pub fn renamable_name(&self, position: Hex) -> Option<&str> {
        self.game.renamable_name(self.rename_side()?, position)
    }

    pub fn rename_unit(&mut self, position: Hex, name: &str) -> bool {
        let Some(side) = self.rename_side() else { return false };
        if !self.game.rename_unit(side, position, name) { return false; }
        self.history.push(crate::save_replay::Event::Rename(position, name.to_owned()));
        true
    }

    pub fn debug_change_side(&mut self, at: Hex) -> Result<bool, MatchError> {
        if self.computer_action.is_some() || self.dialogue().is_some() || !self.game.debug_change_side(at)? {
            return Ok(false);
        }
        self.finish_debug(crate::save_replay::Event::ChangeSide(at));
        Ok(true)
    }

    pub fn debug_kill(&mut self, at: Hex) -> Result<bool, MatchError> {
        if self.computer_action.is_some() || self.dialogue().is_some() || !self.game.debug_kill(at)? {
            return Ok(false);
        }
        self.finish_debug(crate::save_replay::Event::DebugKill(at));
        Ok(true)
    }

    pub fn debug_teleport(&mut self, from: Hex, to: Hex) -> Result<bool, MatchError> {
        if self.computer_action.is_some() || self.dialogue().is_some() || !self.game.debug_teleport(from, to)? {
            return Ok(false);
        }
        self.finish_debug(crate::save_replay::Event::DebugTeleport(from, to));
        Ok(true)
    }

    pub fn debug_create(&mut self, at: Hex, unit: &engine_lite::fixed_match::DebugUnit) -> Result<bool, MatchError> {
        if self.computer_action.is_some() || self.dialogue().is_some() || !self.game.debug_create(at, unit)? {
            return Ok(false);
        }
        self.finish_debug(crate::save_replay::Event::DebugCreate(at, unit.clone()));
        Ok(true)
    }

    fn finish_debug(&mut self, event: crate::save_replay::Event) {
        self.history.push(event);
        self.redo = Default::default();
        self.tutorial_undo = None;
        self.refresh();
    }

    pub fn can_finish_attack(&self, preview: &engine_lite::fixed_match::attack_preview::AttackPreview) -> bool {
        self.legal_actions.contains(&Action::Attack(preview.choice)) && preview.matches_current(&self.game)
    }

    pub fn attack_previews(&self, from: Hex, to: Hex) -> Vec<engine_lite::fixed_match::attack_preview::AttackPreview> {
        if self.computer_action.is_some() { return Vec::new(); }
        self.game.attack_previews(from, to)    }

    /// Limit the actions offered by the interface during a scripted tutorial step.
    pub fn retain_actions(&mut self, allowed: impl FnMut(&Action) -> bool) {
        let previous_len = self.legal_actions.len();
        self.legal_actions.retain(allowed);
        if self.legal_actions.len() != previous_len {
            self.action_hints.get_mut().invalidate();
        }
    }

    pub fn advancement_choices(&self, position: Hex) -> Vec<String> {
        if self.computer_action.is_some() { return Vec::new(); }
        self.game.advancement_choices(position)
    }

    pub fn recall_info(&self, id: &str) -> Option<RecallInfo<'_>> {
        if self.computer_action.is_some() { return None; }
        self.game.recall_info(id)
    }

    pub fn empty_recall_sites(&self) -> Option<&std::collections::BTreeSet<Hex>> {
        self.empty_recall_sites.as_ref()
    }

    pub fn leader_recruitment(&self, at: Hex) -> Option<(Hex, Vec<Action>)> {
        if self.whiteboard.active && self.whiteboard.moves().any(|plan| plan.from == at) {
            return None;
        }
        self.game.leader_recruitment(self.observation()?, at, self.castle_actions())
    }

    pub fn apply(&mut self, action: Action) -> Result<MatchState, MatchError> {
        self.apply_with_advancement(action, None)
    }

    pub fn apply_with_advancement(&mut self, action: Action, attacker: Option<&str>) -> Result<MatchState, MatchError> {
        self.apply_recording_walk(action, attacker, None)
    }

    pub fn apply_recording_walk(&mut self, action: Action, attacker: Option<&str>, trace: Option<&mut Vec<Hex>>) -> Result<MatchState, MatchError> {
        let seed = self.live_seed(Some(&action));
        self.apply_with_seed(action, attacker, trace, seed, None)
    }

    pub fn interrupted_move(&self, from: Hex) -> Option<InterruptedMove> {
        if self.dialogue().is_some() || self.computer_action.is_some() { return None; }
        let view = self.observation()?;
        if !view.units.iter().any(|unit| unit.position == from && unit.side == view.side) { return None; }
        let interrupted = self.game.interrupted_move(from)?;
        self.legal_actions.contains(&Action::Move { from, to: interrupted.destination }).then_some(interrupted)
    }

    pub fn apply_ordered_move(&mut self, from: Hex, to: Hex, order: MoveOrder, trace: &mut Vec<Hex>)
        -> Result<MatchState, MatchError>
    {
        let action = Action::Move { from, to };
        let seed = self.live_seed(Some(&action));
        self.apply_with_seed(action, None, Some(trace), seed, Some(order))
    }

    pub(crate) fn apply_with_seed(&mut self, action: Action, attacker: Option<&str>, trace: Option<&mut Vec<Hex>>,
        seed: Option<u32>, order: Option<MoveOrder>) -> Result<MatchState, MatchError> {
        if self.computer_action.is_some() || self.dialogue().is_some()
            || (action == Action::EndTurn && self.tutorial_end_turn_denial().is_some()) {
            return Err(MatchError::ActionUnavailable);
        }
        let state = match action {
            Action::Move { from, to } if trace.is_some() || order.is_some() => {
                self.last_combat = None;
                let mut ignored = Vec::new();
                self.game.with_command_seed(seed, |game| game.move_with_order(from, to, order, trace.unwrap_or(&mut ignored)))?
            }
            _ => self.commit(action.clone(), attacker, seed)?,
        };
        self.tutorial_undo = match (&action, self.game.take_tutorial_undo_print()) {
            (Action::Move { from, .. }, Some(text)) => Some((self.history.len(), *from, text)),
            _ => None,
        };
        use crate::save_replay::Event;
        self.history.push(match (action, order) {
            (Action::Move { from, to }, Some(order)) => Event::OrderedMove { from, to, order, seed },
            (action, _) => Event::Player(action, attacker.map(str::to_owned), seed),
        });
        self.redo = Default::default();
        self.refresh();
        Ok(state)
    }
}

fn computer_choice(view: &Observation, actions: &[Action]) -> Action {
    let tactical = attack_or_approach(view, actions);
    if let Some(attack @ Action::Attack(_)) = tactical {
        return attack.clone();
    }
    if let Some(recruit) = actions.iter().find(|a| matches!(a, Action::Recruit { .. })) {
        return recruit.clone();
    }
    if let Some(approach) = tactical {
        return approach.clone();
    }

    // Scout towards an unseen neighbor using only the player's known board.
    let visible: std::collections::HashSet<_> = view.tiles.iter()
        .filter(|tile| tile.visible).map(|tile| tile.position).collect();
    actions.iter().filter_map(|action| {
        let Action::Move { from, to } = action else { return None };
        let frontier = to.neighbors().filter(|hex| {
            (0..view.width).contains(&hex.x) && (0..view.height).contains(&hex.y) && !visible.contains(hex)
        }).count();
        (frontier > 0).then_some(((frontier, from.distance(*to)), action))
    }).max_by_key(|(score, _)| *score).map_or(Action::EndTurn, |(_, action)| action.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_lite::{board::AttackChoice, hex::Hex, scenario_bundle::Bundle};

    #[test]
    fn interrupted_move_replays_the_stop_and_continues_past_a_second_sighting() {
        use crate::save_replay::Event;
        let border = ["Xv"; 19].join(",");
        let mut row = ["Gg"; 19];
        row[0] = "Xv";
        row[1] = "1 Gg";
        row[13] = "2 Gg";
        row[18] = "Xv";
        let row = row.join(",");
        let source = format!(r#"
[terrain_type]
id=flat
string=Gg
[/terrain_type]
[units]
[unit_type]
id=Scout
movement=9
hitpoints=32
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
side=1
type=Scout
fog=yes
[/side]
[side]
side=2
type=Scout
fog=yes
[unit]
type=Scout
x,y=15,1
[/unit]
[/side]
[/scenario]"#);
        let bundle = Bundle::parse(source.as_bytes()).unwrap();
        let start = || Session::new(bundle.start(1, |_| unreachable!()).unwrap());
        let at = |x| Hex { x, y: 0 };
        let mut live = start();
        live.enable_fresh_command_seeds();
        live.live_command_seed = Some(|| 1234);
        let mut path = Vec::new();
        live.apply_recording_walk(Action::Move { from: at(0), to: at(6) }, None, Some(&mut path)).unwrap();
        assert_eq!(path.last(), Some(&at(2)));
        assert_eq!(live.interrupted_move(at(2)), Some(InterruptedMove { destination: at(6), enemies: 1, friends: 0 }));
        assert!(live.interrupted_move(at(12)).is_none());
        assert!(!live.observation().unwrap().units.iter().any(|u| u.position == at(14)));
        let mut loaded = start();
        Event::decode(&live.history()[0].encode()).unwrap().apply(&mut loaded).unwrap();
        assert_eq!(loaded.interrupted_move(at(2)), live.interrupted_move(at(2)));
        loaded.apply(Action::Move { from: at(2), to: at(6) }).unwrap();
        assert!(loaded.interrupted_move(at(4)).is_some());

        live.apply_ordered_move(at(2), at(6), MoveOrder::Continue, &mut path).unwrap();
        assert_eq!(path, [at(2), at(3), at(4), at(5), at(6)]);
        assert!(live.interrupted_move(at(6)).is_none());
        assert!(live.observation().unwrap().units.iter().any(|u| u.position == at(14)));
        let mut replay = start();
        for command in live.history() { Event::decode(&command.encode()).unwrap().apply(&mut replay).unwrap(); }
        assert_eq!(live.observation(), replay.observation());
        assert_eq!(live.history(), replay.history());
    }

    #[test]
    fn delayed_shroud_withholds_scouted_enemies_and_replays_the_players_updates() {
        use crate::save_replay::Event;
        let source = r#"
[terrain_type]
id=flat
string=Gg
[/terrain_type]
[units]
[unit_type]
id=Scout
movement=6
vision=0
hitpoints=25
[movement_costs]
flat=1
[/movement_costs]
[attack]
range=melee
damage=2
number=1
[/attack]
[/unit_type]
[/units]
[scenario]
map_data="Xv,Xv,Xv,Xv,Xv,Xv,Xv
Xv,1 Gg,Gg,Gg,Gg,2 Gg,Xv
Xv,Xv,Xv,Xv,Xv,Xv,Xv"
[side]
type=Scout
fog=yes
[/side]
[side]
type=Scout
[/side]
[/scenario]"#;
        let bundle = Bundle::parse(source.as_bytes()).unwrap();
        let start = || Session::new(bundle.start(2, |_| unreachable!()).unwrap());
        let mut game = start();
        let at = |x| Hex { x, y: 0 };
        assert_eq!(game.shroud_updates_delayed(), Some(false));
        assert!(!game.update_shroud_now());
        assert!(game.toggle_shroud_updates());
        game.apply(Action::Move { from: at(0), to: at(3) }).unwrap();
        let enemy = |session: &Session<'_>| session.observation().unwrap().units.iter().any(|u| u.side == 2);
        assert!(game.can_undo_move());
        let mut immediate = start();
        immediate.apply(Action::Move { from: at(0), to: at(1) }).unwrap();
        assert!(!immediate.can_undo_move());
        // Cancel the pending move, then commit sight. Its undone route must stay secret.
        let mut canceled = start();
        canceled.toggle_shroud_updates();
        canceled.apply(Action::Move { from: at(0), to: at(3) }).unwrap();
        assert_eq!(canceled.undo_move(|| Ok(start())).unwrap(), Some(at(0)));
        assert!(canceled.update_shroud_now());
        assert!(!enemy(&canceled));
        assert!(canceled.redo_moves().is_empty());
        assert!(!enemy(&game));
        assert!(!game.legal_actions().iter().any(|a| matches!(a, Action::Attack(_))));

        let mut resumed = start();
        for event in game.history() { Event::decode(&event.encode()).unwrap().apply(&mut resumed).unwrap(); }
        assert_eq!(resumed.shroud_updates_delayed(), Some(true));
        assert!(!enemy(&resumed));
        assert!(game.update_shroud_now());
        assert!(!game.can_undo_move());
        Event::decode(&game.history().last().unwrap().encode()).unwrap().apply(&mut resumed).unwrap();
        assert_eq!(game.observation(), resumed.observation());
        assert!(enemy(&resumed));
        assert!(resumed.legal_actions().iter().any(|a| matches!(a, Action::Attack(_))));
        assert_eq!(resumed.shroud_updates_delayed(), Some(true));
        resumed.apply(Action::EndTurn).unwrap();
        assert_eq!(resumed.shroud_updates_delayed(), None);
        assert!(!resumed.toggle_shroud_updates());
        resumed.apply(Action::EndTurn).unwrap();
        assert_eq!(resumed.shroud_updates_delayed(), Some(true));

        let mut toggled = start();
        assert!(toggled.toggle_shroud_updates());
        toggled.apply(Action::Move { from: at(0), to: at(3) }).unwrap();
        assert!(toggled.toggle_shroud_updates());
        assert!(enemy(&toggled));
        assert_eq!(toggled.shroud_updates_delayed(), Some(false));

        let black = Bundle::parse(source.replace("fog=yes", "shroud=yes\nauto_shroud=no").as_bytes()).unwrap();
        let mut exploring = Session::new(black.start(2, |_| unreachable!()).unwrap());
        assert_eq!(exploring.shroud_updates_delayed(), Some(true));
        exploring.apply(Action::Move { from: at(0), to: at(1) }).unwrap();
        let known = |s: &Session<'_>| s.observation().unwrap().tiles.iter().any(|t| t.position == at(2));
        assert!(!known(&exploring));
        assert!(exploring.update_shroud_now());
        assert!(known(&exploring));
        // Returning home before ending the turn still explores the travelled trail.
        exploring.apply(Action::Move { from: at(1), to: at(2) }).unwrap();
        exploring.apply(Action::Move { from: at(2), to: at(0) }).unwrap();
        exploring.apply(Action::EndTurn).unwrap();
        exploring.apply(Action::EndTurn).unwrap();
        assert!(exploring.observation().unwrap().tiles.iter().any(|t| t.position == at(3)));
    }

    #[test]
    fn linger_uses_the_last_round_color_after_messages_and_the_report_close() {
        for (configuration, after_dialogue, after_report) in [
            ("", false, true),
            ("carryover_report=no", true, true),
            ("carryover_report=no\nlinger_mode=no", false, false),
        ] {
            let scenario = format!(r#"
[units]
[unit_type]
id=Guard
hitpoints=20
[/unit_type]
[/units]
[scenario]
map_data="Xv,Xv,Xv,Xv
Xv,1 Gg,2 Gg,Xv
Xv,Xv,Xv,Xv"
[time]
id=dusk
red=-16
blue=8
[/time]
[side]
type=Guard
[/side]
[side]
type=Guard
[/side]
[event]
name=side 1 turn end
[message]
speaker=narrator
message=Victory!
[/message]
[endlevel]
{configuration}
[/endlevel]
[/event]
[/scenario]"#);
            let bundle = Bundle::parse(scenario.as_bytes()).unwrap();
            let mut session = Session::new(bundle.start(9, |_| unreachable!()).unwrap());
            assert_eq!(session.linger_color(true), None);
            session.apply(Action::EndTurn).unwrap();
            assert_eq!(session.dialogue().unwrap().text, "Victory!");
            assert_eq!(session.linger_color(true), None);
            session.dismiss_dialogue();
            assert_eq!(session.linger_color(false), after_dialogue.then_some([-16, 0, 8]));
            assert_eq!(session.linger_color(true), after_report.then_some([-16, 0, 8]));
        }
    }

    #[test]
    fn campaign_guardians_hold_their_ground_until_they_can_strike() {
        let level = r#"
[terrain_type]
id=flat
string=Gg
[/terrain_type]
[units]
[movetype]
name=foot
[movement_costs]
flat=1
[/movement_costs]
[/movetype]
[unit_type]
id=Quintain
movement_type=foot
movement=1
hitpoints=58
[attack]
range=melee
damage=3
number=5
[/attack]
[/unit_type]
[/units]
[scenario]
map_data="Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv
Xv,1 Gg,Gg,Gg,Gg,Gg,Gg,Xv
Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv"
[side]
type=Quintain
controller=human
[/side]
[side]
controller=ai
no_leader=yes
defeat_condition=never
fog=FOG
[/side]
[event]
name=start
[unit]
side=2
x,y=START,1
type=Quintain
ai_special=ROLE
[/unit]
[/event]
[/scenario]"#;
        let enemy = Hex::from_wml(1, 1).unwrap();
        for (role, start, fog, expected) in [
            ("guardian", 6, "no", Action::EndTurn),
            ("guardian", 6, "yes", Action::EndTurn),
            ("", 6, "no", Action::Move { from: Hex::from_wml(6, 1).unwrap(), to: Hex::from_wml(5, 1).unwrap() }),
            ("guardian", 3, "no", Action::Move { from: Hex::from_wml(3, 1).unwrap(), to: Hex::from_wml(2, 1).unwrap() }),
            ("guardian", 2, "no", Action::Attack(AttackChoice { from: Hex::from_wml(2, 1).unwrap(), to: enemy, weapon: 0 })),
        ] {
            let cfg = level.replace("START", &start.to_string()).replace("ROLE", role).replace("FOG", fog);
            let bundle = Bundle::parse(cfg.as_bytes()).unwrap();
            let mut session = Session::with_players(bundle.start_with_controllers(4, |_| unreachable!(), None, true).unwrap(), Players::Campaign);
            session.apply(Action::EndTurn).unwrap();
            if fog == "yes" {
                assert!(session.game.observation_for(2).unwrap().units.iter().all(|unit| unit.side == 2));
            }
            assert_eq!(session.computer_action.as_ref(), Some(&expected));
            if role == "guardian" && start == 3 {
                session.play_computer_action().unwrap();
                assert_eq!(session.computer_action, Some(Action::Attack(AttackChoice {
                    from: Hex::from_wml(2, 1).unwrap(), to: enemy, weapon: 0,
                })));
            }
        }
    }

    #[test]
    fn campaign_ai_takes_its_turn_while_each_local_player_sees_only_their_own_view() {
        // The first side defaults to AI. The last side is explicitly empty.
        let bundle = Bundle::parse(br#"[units]
[unit_type]
id=Guard
hitpoints=20
movement=0
[/unit_type]
[/units]
[scenario]
map_data="Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv
Xv,1 Gg,Gg,2 Gg,Gg,3 Gg,Gg,4 Gg,Gg,Xv
Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv"
[side]
type=Guard
[/side]
[side]
controller=human
type=Guard
team_name=allies
share_vision=none
fog=yes
gold=22
[/side]
[side]
controller=human
type=Guard
team_name=allies
share_vision=none
gold=33
[/side]
[side]
controller=null
type=Guard
[/side]
[event]
name=start
[message]
speaker=narrator
side_for=1
message=AI orders
[/message]
[message]
speaker=narrator
side_for=2
message=Human orders
[/message]
[/event]
[/scenario]"#).unwrap();
        let mut session = Session::with_players(bundle.start_with_controllers(1, |_| unreachable!(), None, true).unwrap(), Players::Campaign);
        let view = session.observation().unwrap();
        assert_eq!((view.side, view.gold), (2, Some(22)));
        assert_eq!(session.dialogue().unwrap().text, "Human orders");
        assert!(session.legal_actions().is_empty());
        assert!(!session.play_computer_action().unwrap());
        session.dismiss_dialogue();
        assert!(session.play_computer_action().unwrap());
        assert_eq!(session.observation().unwrap().side, 2);
        assert!(session.legal_actions().contains(&Action::EndTurn));
        session.apply(Action::EndTurn).unwrap();
        assert_eq!(session.observation().unwrap().side, 3);
        assert!(!session.play_computer_action().unwrap());
        session.apply(Action::EndTurn).unwrap();
        assert_eq!(session.observation().unwrap().side, 2);
        assert!(session.legal_actions().is_empty());
        assert_eq!(session.apply(Action::EndTurn), Err(MatchError::ActionUnavailable));
        assert_eq!(session.state(), MatchState::Playing(engine_lite::turn::Turn { round: 2, side: 1 }));
    }

    #[test]
    fn a_reserved_campaign_turn_ends_without_building_its_decision() {
        let bundle = Bundle::parse(br#"[units]
[unit_type]
id=Guard
hitpoints=20
movement=0
[/unit_type]
[/units]
[scenario]
map_data="Xv,Xv,Xv,Xv,Xv
Xv,1 Gg,Gg,2 Gg,Xv
Xv,Xv,Xv,Xv,Xv"
[side]
side=1
controller=reserved
type=Guard
[/side]
[side]
side=2
controller=human
type=Guard
gold=23
[/side]
[/scenario]"#).unwrap();
        let before = REFRESH_DECISIONS.get();
        let game = bundle.start_with_controllers(1, |_| unreachable!(), None, true).unwrap();
        let mut session = Session::with_players(game, Players::Campaign);
        let view = session.observation().unwrap();
        assert_eq!(session.state(), MatchState::Playing(engine_lite::turn::Turn { round: 1, side: 1 }));
        assert_eq!((view.side, view.gold), (2, Some(23)));
        assert!(session.legal_actions().is_empty());
        assert_eq!(REFRESH_DECISIONS.get(), before);

        assert!(session.play_computer_action().unwrap());
        assert_eq!(session.state(), MatchState::Playing(engine_lite::turn::Turn { round: 1, side: 2 }));
        assert!(session.legal_actions().contains(&Action::EndTurn));
        assert_eq!(REFRESH_DECISIONS.get(), before + 1);
    }

    #[test]
    fn campaign_controller_changes_reassign_input_and_view_during_play_and_replay() {
        let bundle = Bundle::parse(br#"[units]
[unit_type]
id=Guard
hitpoints=20
movement=0
[/unit_type]
[/units]
[scenario]
map_data="Xv,Xv,Xv,Xv,Xv
Xv,1 Gg,Gg,2 Gg,Xv
Xv,Xv,Xv,Xv,Xv"
[side]
controller=human
type=Guard
[/side]
[side]
controller=null
type=Guard
fog=yes
[/side]
[event]
name=side 1 turn 1
[modify_side]
side=1
controller=ai
hidden=no
[/modify_side]
[modify_side]
side=2
controller=human
gold=23
[/modify_side]
[/event]
[event]
name=side 2 turn 1
[modify_side]
side=2
controller=null
[/modify_side]
[/event]
[event]
name=side 1 turn 2
[modify_side]
side=1
controller=human
[/modify_side]
[modify_side]
side=2
controller=null
[/modify_side]
[/event]
[/scenario]"#).unwrap();
        let start = || Session::with_players(bundle.start_with_controllers(17, |_| unreachable!(), None, true).unwrap(), Players::Campaign);
        let mut live = start();
        let view = live.observation().unwrap();
        assert_eq!((view.side, view.gold), (2, Some(23)));
        assert!(live.legal_actions().is_empty());
        assert!(live.play_computer_action().unwrap());
        assert_eq!(live.observation().unwrap().side, 2);
        // A currently playing side cannot be changed to null.
        assert!(live.legal_actions().contains(&Action::EndTurn));
        live.apply(Action::EndTurn).unwrap();
        assert_eq!(live.observation().unwrap().side, 1);
        assert_eq!(live.game.side_controllers().collect::<Vec<_>>(), [SideController::Human, SideController::Empty]);
        let mut replay = start();
        for event in live.history() { event.apply(&mut replay).unwrap(); }
        assert_eq!(replay.state(), live.state());
        assert_eq!(replay.observation(), live.observation());
        assert_eq!(replay.legal_actions(), live.legal_actions());
    }

    #[test]
    fn shows_only_the_human_viewers_messages_in_authored_order() {
        let bundle = Bundle::parse(br#"
[units]
[unit_type]
id=Guard
hitpoints=20
movement=0
[/unit_type]
[/units]
[scenario]
map_data="Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv
Xv,1 Gg,Gg,Gg,Gg,Gg,2 Gg,Xv
Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv"
[side]
type=Guard
id=captain
name=Captain Arin
profile=portraits/captain.webp
fog=yes
[/side]
[side]
type=Guard
id=bandit
[/side]
[event]
name=start
[message]
speaker=narrator
side_for=2
message=Second side only
[/message]
[message]
speaker=bandit
message=Hidden enemy
[/message]
[message]
speaker=narrator
image=wesnoth-icon.png
message=On arrival
[/message]
[message]
speaker=captain
message=Defend the fort
[/message]
[/event]
[event]
name=side 2 turn
[message]
speaker=narrator
side_for=2
message=Enemy orders
[/message]
[message]
speaker=narrator
side_for=1
message=Nightfall
[/message]
[/event]
[/scenario]"#).unwrap();
        let mut session = Session::with_players(bundle.start(1, |_| unreachable!()).unwrap(), Players::VersusComputer);
        let line = session.dialogue().unwrap();
        assert_eq!(line.text, "On arrival");
        assert_eq!(line.image.as_deref(), Some("wesnoth-icon.png"));
        assert_eq!(session.apply(Action::EndTurn), Err(MatchError::ActionUnavailable));
        session.dismiss_dialogue();
        let line = session.dialogue().unwrap();
        assert_eq!(line.text, "Defend the fort");
        assert_eq!(line.caption.as_deref(), Some("Captain Arin"));
        assert_eq!(line.image.as_deref(), Some("portraits/captain.webp"));
        session.dismiss_dialogue();
        assert!(session.dialogue().is_none());
        session.apply(Action::EndTurn).unwrap();
        assert_eq!(session.dialogue().unwrap().text, "Nightfall");
        assert!(!session.play_computer_action().unwrap());
        session.dismiss_dialogue();
        assert!(session.play_computer_action().unwrap());
    }

    #[test]
    fn computer_recruits_or_scouts_when_no_enemy_is_visible() {
        use engine_lite::observation::ObservedTile;

        let home = Hex { x: 0, y: 0 };
        let edge = Hex { x: 1, y: 0 };
        let view = Observation {
            side: 2, allied_sides: vec![2], gold: Some(50), width: 3, height: 1,
            tiles: [home, edge].into_iter().map(|position| ObservedTile {
                position, terrain: "Kh".into(), visible: true, village_owner: None, time_color: [0; 3],
            }).collect(),
            units: vec![],
        };
        let scout = Action::Move { from: home, to: edge };
        let recruit = Action::Recruit { unit_type: "Scout".into(), to: edge };
        assert_eq!(computer_choice(&view, &[scout.clone(), recruit.clone(), Action::EndTurn]), recruit);
        assert_eq!(computer_choice(&view, &[scout.clone(), Action::EndTurn]), scout);
        assert_eq!(computer_choice(&view, &[Action::EndTurn]), Action::EndTurn);
    }

    #[test]
    fn objectives_wait_for_dialogue_and_their_human_side_and_stay_read_on_reload() {
        use crate::save_replay::Event;
        let source = br#"[units]
[unit_type]
id=Scout
hitpoints=20
[/unit_type]
[/units]
[scenario]
map_data="Xv,Xv,Xv,Xv
Xv,1 Gg,2 Gg,Xv
Xv,Xv,Xv,Xv"
[side]
type=Scout
controller=human
[/side]
[side]
type=Scout
controller=ai
[/side]
[event]
name=prestart
[objectives]
side=0
silent=yes
[objective]
condition=win
description=Investigate the river fort
[/objective]
[/objectives]
[/event]
[event]
name=start
[message]
speaker=narrator
message=The South Guard has fallen.
[/message]
[/event]
[event]
name=side 2 turn
[show_objectives]
side=1
[/show_objectives]
[/event]
[event]
name=side 1 turn 3
[show_objectives]
side=1
[/show_objectives]
[objectives]
side=1
silent=yes
[objective]
condition=win
description=Guard the citadel
[/objective]
[/objectives]
[/event]
[/scenario]"#;
        let bundle = Bundle::parse(source).unwrap();
        let start = || Session::with_players(bundle.start(17, |_| unreachable!()).unwrap(), Players::VersusComputer);
        let mut live = start();
        assert!(live.dialogue().is_some());
        assert!(!live.acknowledge_objectives());
        live.dismiss_dialogue();
        assert!(live.has_objective_notice());
        assert!(live.acknowledge_objectives());
        assert!(!live.acknowledge_objectives());
        live.apply(Action::EndTurn).unwrap();
        assert!(!live.has_objective_notice());
        while live.play_computer_action().unwrap() {}
        assert!(live.has_objective_notice());
        let mut resumed = start();
        for event in live.history() { Event::decode(&event.encode()).unwrap().apply(&mut resumed).unwrap(); }
        assert!(resumed.has_objective_notice());
        assert!(live.acknowledge_objectives());
        live.history().last().unwrap().apply(&mut resumed).unwrap();
        assert!(!resumed.has_objective_notice());
        assert_eq!(live.history(), resumed.history());
        live.apply(Action::EndTurn).unwrap();
        while live.play_computer_action().unwrap() {}
        assert_eq!(live.objectives().unwrap().victory, ["Guard the citadel"]);
        assert!(!live.has_objective_notice());
    }

    #[test]
    fn desktop_objectives_follow_the_viewer_and_ordered_side_events() {
        let source = br#"[units]
[unit_type]
id=Scout
hitpoints=20
[/unit_type]
[/units]
[scenario]
map_data="Xv,Xv,Xv,Xv
Xv,1 Gg,2 Gg,Xv
Xv,Xv,Xv,Xv"
[side]
type=Scout
[/side]
[side]
type=Scout
[/side]
[event]
name=prestart
[objectives]
side=0
[objective]
condition=win
description= _ "Reach the keep"
[/objective]
[objective]
condition=lose
description=Loss of the scout
[/objective]
[objective]
condition=win
description=Secret goal
[show_if]
[have_unit]
id=hidden
[/have_unit]
[/show_if]
[/objective]
[/objectives]
[/event]
[event]
name=side 2 turn
[objectives]
side=2
[objective]
condition=win
description=Defend the keep
[/objective]
[/objectives]
[/event]
[/scenario]"#;
        let bundle = engine_lite::scenario_bundle::Bundle::parse(source).unwrap();
        let mut session = Session::new(bundle.start(7, |_| unreachable!()).unwrap());
        let mut versus = Session::with_players(bundle.start(7, |_| unreachable!()).unwrap(), Players::VersusComputer);
        versus.apply(Action::EndTurn).unwrap();
        assert_eq!(versus.objectives().unwrap().victory, ["Reach the keep"]);
        let first = session.objectives().unwrap();
        assert_eq!(first.victory, ["Reach the keep"]);
        assert_eq!(first.defeat, ["Loss of the scout"]);
        session.apply(Action::EndTurn).unwrap();
        assert_eq!(session.objectives().unwrap().victory, ["Defend the keep"]);
        assert!(session.objectives().unwrap().defeat.is_empty());
        session.apply(Action::EndTurn).unwrap();
        assert_eq!(session.objectives().unwrap().victory, ["Reach the keep"]);
    }

    #[test]
    fn shows_the_current_global_period_across_side_and_round_changes() {
        let bundle = Bundle::parse(br#"
            [units]
                [unit_type]
                    id=Guard
                    hitpoints=10
                [/unit_type]
            [/units]
            [scenario]
                turns=2
                current_time=1
                map_data="Xv,Xv,Xv,Xv
Xv,1 Gg,2 Gg,Xv
Xv,Xv,Xv,Xv"
                [time]
                    id=custom_light
                    lawful_bonus=13
                [/time]
                [time]
                    id=first_watch
                    lawful_bonus=-25
                [/time]
                [time_area]
                    x,y=1,1
                    [time]
                        id=local_cavern
                        red=-31
                        blue=16
                        lawful_bonus=-40
                    [/time]
                [/time_area]
                [side]
                    type=Guard
                [/side]
                [side]
                    type=Guard
                [/side]
            [/scenario]
        "#).unwrap();
        let mut session = Session::new(bundle.start(19, |_| unreachable!()).unwrap());
        let observed_colors: Vec<_> = session.observation().unwrap().tiles.iter()
            .map(|tile| (tile.position, tile.time_color)).collect();
        assert_eq!(observed_colors, [(Hex { x: 0, y: 0 }, [-31, 0, 16]), (Hex { x: 1, y: 0 }, [0; 3])]);
        let local = session.time_report(Some(Hex { x: 0, y: 0 })).unwrap();
        assert_eq!((local.current + 1, local.schedule.len(), local.lawful), (1, 1, -40));
        for expected in [("first_watch", -25), ("first_watch", -25), ("custom_light", 13), ("custom_light", 13)] {
            let period = session.global_time_of_day().unwrap();
            assert_eq!((period.id.as_str(), period.lawful_bonus), expected);
            let report = session.time_report(None).unwrap();
            assert_eq!(report.schedule.len(), 2);
            assert_eq!(report.current + 1, if expected.0 == "first_watch" { 2 } else { 1 });
            session.apply(Action::EndTurn).unwrap();
        }
        assert!(session.global_time_of_day().is_none());
    }

    #[test]
    fn default_move_and_recruit_record_their_own_rng_and_leave_the_campaign_stream_at_its_checkpoint() {
        use crate::save_replay::Event;
        let source = "[terrain_type]\nstring=Kh\nid=keep\nrecruit_from=yes\nrecruit_onto=yes\n[/terrain_type]\n\
            [terrain_type]\nstring=Ch\nid=castle\nrecruit_onto=yes\n[/terrain_type]\n\
            [units]\n[movetype]\nname=foot\n[movement_costs]\nkeep=1\ncastle=1\n[/movement_costs]\n[/movetype]\n\
            [unit_type]\nid=Guard\nmovement_type=foot\ncost=10\nmovement=5\nhitpoints=30\nnum_traits=2\n[/unit_type]\n\
            [trait]\nid=quick\n[/trait]\n[trait]\nid=strong\n[/trait]\n[/units]\n\
            [scenario]\nnext_scenario=westin\nmap_data=\"Xv,Xv,Xv,Xv,Xv,Xv,Xv\nXv,1 Kh,Ch,Ch,Ch,2 Kh,Xv\nXv,Xv,Xv,Xv,Xv,Xv,Xv\"\n\
            [side]\nid=Captain\ncontroller=human\ntype=Guard\nrecruit=Guard\ngold=100\n[/side]\n[side]\ntype=Guard\n[/side]\n\
            [event]\nname=moveto\n[unit]\ntype=Guard\nid=Ufes\nside=1\nx,y=4,1\n\
            [modifications]\n[trait]\nid=loyal\n[/trait]\n[/modifications]\n[/unit]\n\
            [endlevel]\nresult=victory\n[/endlevel]\n[/event]\n[/scenario]";
        let bundle = Bundle::parse(source.as_bytes()).unwrap();
        let start = || Session::with_players(bundle.start(5489, |_| unreachable!()).unwrap(), Players::Campaign);
        let mut game = start();
        game.enable_fresh_command_seeds();
        game.live_command_seed = Some(|| 5489);
        let recruit = Action::Recruit { to: Hex { x: 1, y: 0 }, unit_type: "Guard".into() };
        game.apply(recruit.clone()).unwrap();
        let movement = Action::Move { from: Hex { x: 0, y: 0 }, to: Hex { x: 2, y: 0 } };
        let mut trace = Vec::new();
        game.apply_recording_walk(movement.clone(), None, Some(&mut trace)).unwrap();
        assert!(!trace.is_empty());
        let next_seed = |session: &Session<'_>| {
            assert_eq!(session.state(), MatchState::CampaignVictory);
            let mut route = engine_lite::fixed_match::carryover::CampaignCarryover::default();
            session.store_campaign_survivors(&mut route);
            route.scenario_seed(5489)
        };
        assert_eq!(next_seed(&game), 3_499_211_612);
        assert_eq!(game.history(), [Event::Player(recruit, None, Some(5489)), Event::Player(movement, None, Some(5489))]);
        let mut restored = start();
        for event in game.history() { Event::decode(&event.encode()).unwrap().apply(&mut restored).unwrap(); }
        assert_eq!(restored.observation(), game.observation());
        assert_eq!(next_seed(&restored), next_seed(&game));
    }

    #[test]
    fn saved_attacks_replay_their_own_seed_and_leave_future_commands_live() {
        use crate::save_replay::Event;
        let bundle = Bundle::parse(br#"
[terrain_type]
id=flat
string=Gg
[/terrain_type]
[units]
[movetype]
name=foot
[defense]
flat=50
[/defense]
[/movetype]
[unit_type]
id=Guard
movement_type=foot
hitpoints=40
[attack]
range=melee
damage=3
number=1
[/attack]
[/unit_type]
[/units]
[scenario]
map_data="Xv,Xv,Xv,Xv
Xv,1 Gg,2 Gg,Xv
Xv,Xv,Xv,Xv"
[side]
type=Guard
random_traits=no
[/side]
[side]
type=Guard
random_traits=no
[/side]
[/scenario]"#).unwrap();
        let start = || Session::with_players(bundle.start(11, |_| unreachable!()).unwrap(), Players::VersusComputer);
        let mut live = start();
        live.live_command_seed = Some(|| 5489);
        let attack = Action::Attack(AttackChoice {
            from: Hex { x: 0, y: 0 }, to: Hex { x: 1, y: 0 }, weapon: 0,
        });
        live.apply(attack.clone()).unwrap();
        let saved = live.history()[0].clone();
        assert_eq!(saved, Event::Player(attack.clone(), None, Some(5489)));
        let mut old = saved.encode();
        let seed = old.attributes.remove("command_seed").unwrap();
        old.attributes.insert("attack_seed".into(), seed);
        assert_eq!(Event::decode(&old).unwrap(), saved);
        let mut attack_only = start();
        attack_only.enable_fresh_attack_seeds();
        assert!(attack_only.live_seed(Some(&attack)).is_some());
        assert!(attack_only.live_seed(Some(&Action::Move { from: Hex { x: 0, y: 0 }, to: Hex { x: 1, y: 0 } })).is_none());
        let mut restored = start();
        restored.live_command_seed = Some(|| 3);
        Event::decode(&saved.encode()).unwrap().apply(&mut restored).unwrap();
        assert_eq!(restored.observation(), live.observation());
        assert_eq!(restored.history(), live.history());

        live.apply(Action::EndTurn).unwrap();
        restored.apply(Action::EndTurn).unwrap();
        assert!(live.play_computer_action().unwrap());
        assert_eq!(live.history().last(), Some(&Event::Computer(Some(5489))));
        Event::decode(&live.history().last().unwrap().encode()).unwrap().apply(&mut restored).unwrap();
        assert_eq!(restored.observation(), live.observation());

        let mut alternate = start();
        alternate.live_command_seed = Some(|| 3);
        alternate.apply(attack).unwrap();
        let mut original = start();
        saved.apply(&mut original).unwrap();
        assert_ne!(alternate.observation(), original.observation());
    }

    #[test]
    fn follows_the_active_side_and_keeps_its_updated_board_at_the_end() {
        let bundle = Bundle::parse(
            br#"
            [units]
                [unit_type]
                    id=Fighter
                    hitpoints=10
                    [attack]
                        range=melee
                        damage=1
                        number=1
                    [/attack]
                [/unit_type]
                [unit_type]
                    id=Guard
                    hitpoints=10
                    [attack]
                        range=melee
                        damage=10
                        number=1
                    [/attack]
                [/unit_type]
            [/units]
            [scenario]
                turns=1
                map_data="Xv,Xv,Xv,Xv
Xv,1 Gg,2 Gg,Xv
Xv,Xv,Xv,Xv"
                [side]
                    side=1
                    type=Fighter
                    gold=17
                [/side]
                [side]
                    side=2
                    type=Guard
                    gold=29
                [/side]
            [/scenario]
            "#,
        )
        .unwrap();
        let mut session = Session::new(bundle.start(5489, |_| unreachable!()).unwrap());
        let west = Hex { x: 0, y: 0 };
        let east = Hex { x: 1, y: 0 };
        let mut versus = Session::with_players(bundle.start(5489, |_| unreachable!()).unwrap(), Players::VersusComputer);
        assert!(!versus.play_computer_action().unwrap());
        versus.apply(Action::EndTurn).unwrap();
        assert_eq!(versus.observation().unwrap().side, 1);
        assert_eq!(versus.observation().unwrap().gold, Some(17));
        assert!(versus.legal_actions().is_empty());
        assert_eq!(versus.apply(Action::EndTurn), Err(MatchError::ActionUnavailable));
        assert!(versus.play_computer_action().unwrap());
        assert_eq!(versus.state(), MatchState::Won(2));
        let [guard] = versus.observation().unwrap().units.as_slice() else { panic!("expected only the guard") };
        assert_eq!((guard.side, guard.attacks_left), (2, None));
        assert!(!versus.play_computer_action().unwrap());

        let west_attack = Action::Attack(AttackChoice { from: west, to: east, weapon: 0 });
        let east_attack = Action::Attack(AttackChoice { from: east, to: west, weapon: 0 });

        assert_eq!(session.observation().unwrap().side, 1);
        assert_eq!(session.legal_actions(), [west_attack.clone(), Action::EndTurn]);
        assert!(session.apply(east_attack.clone()).is_err());
        assert_eq!(session.observation().unwrap().side, 1);
        assert_eq!(session.legal_actions(), [west_attack.clone(), Action::EndTurn]);

        session.apply(Action::EndTurn).unwrap();
        assert_eq!(session.observation().unwrap().side, 2);
        assert_eq!(session.legal_actions(), [east_attack, Action::EndTurn]);

        assert_eq!(session.apply(Action::EndTurn).unwrap(), MatchState::Draw);
        assert_eq!(session.state(), MatchState::Draw);
        let view = session.observation().unwrap();
        assert_eq!(view.side, 2);
        assert_eq!(view.units.len(), 2);
        assert!(session.legal_actions().is_empty());

        let mut session = Session::new(bundle.start(5489, |_| unreachable!()).unwrap());
        assert_eq!(session.observation().unwrap().units.len(), 2);
        assert_eq!(session.apply(west_attack).unwrap(), MatchState::Won(2));
        let view = session.observation().unwrap();
        assert_eq!((view.side, view.gold), (1, Some(17)));
        let [survivor] = view.units.as_slice() else {
            panic!("expected only the defending unit to survive");
        };
        assert_eq!((survivor.position, survivor.side, survivor.hitpoints), (east, 2, 9));
        assert_eq!((survivor.moves_left, survivor.attacks_left), (None, None));
        assert!(session.legal_actions().is_empty());
    }
}
