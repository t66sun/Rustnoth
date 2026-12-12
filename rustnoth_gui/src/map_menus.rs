//! Top-level Menu and Actions buttons from the default battlefield theme.
use crate::title_screen::BattleDialog;
use crate::turn_history::Mode;
use engine_lite::{fixed_match::Action, hex::Hex, observation::Observation};
use macroquad::prelude::*;
mod popup;
pub(super) use popup::Art;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Menu,
    Actions,
    Context,
    Turns(Mode),
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Command {
    ContinueMove(Hex, Hex),
    Scenario(usize, Hex),
    Turns(Mode),
    GoTurn(Mode, i32),
    SaveLoadHelp,
    Objectives,
    StatusTable,
    Statistics,
    UnitList,
    Dialog(BattleDialog),
    Save,
    SaveReplay,
    SaveMap,
    Quit,
    QuitDesktop,
    NextUnit,
    Speak,
    EnterCommand,
    ChatLog,
    Planning(bool),
    ExecutePlan,
    ExecuteAllPlans,
    DeletePlan,
    MovePlanUp,
    MovePlanDown,
    ShowEnemyMoves,
    BestEnemyMoves,
    DelayShroud(bool),
    UpdateShroud,
    LabelSettings,
    Recruit,
    RecruitAt(Hex),
    RecallAt(Hex),
    DescribeTerrain(Hex),
    Describe(Hex),
    Rename(Hex),
    ChangeSide(Hex),
    CreateUnit(Hex),
    KillUnit(Hex),
    TeleportUnit(Hex),
    SetLabel(Hex),
    ClearLabels,
    Disband,
    Recall,
    Undo,
    Redo,
    ZoomIn,
    ZoomOut,
    ZoomDefault,
}
impl Command {
    const ZOOM: [Self; 3] = [Self::ZoomIn, Self::ZoomOut, Self::ZoomDefault];
    // The installed hotkeys.cfg and action images use these command IDs.
    // The descriptions are msgids in the wesnoth-lib translation catalog.
    fn metadata(self) -> (&'static str, &'static str) {
        match self {
            Self::ContinueMove(..) => ("continue", "Continue Interrupted Move"),
            Self::Scenario(_, _) => ("", ""),
            Self::Turns(Mode::Load) => ("menu-autosaves", "Load Turn..."),
            Self::Turns(Mode::Replay) => ("menu-quickreplay", "Replay Turn..."),
            Self::GoTurn(Mode::Load, 0) => ("quickload", "Back to Start"),
            Self::GoTurn(Mode::Replay, 0) => ("quickreplay", "Replay from Start"),
            Self::GoTurn(Mode::Load, _) => ("quickload", "Back to Turn $number"),
            Self::GoTurn(Mode::Replay, _) => ("quickreplay", "Replay from Turn $number"),
            Self::SaveLoadHelp => ("help-about-saveload", "Help about save-loading"),
            Self::UnitList => ("unitlist", "Unit List"),
            Self::Objectives => ("objectives", "Objectives"),
            Self::StatusTable => ("statustable", "Status Table"),
            Self::Statistics => ("statistics", "Statistics"),
            Self::Save => ("save", "Save Game"),
            Self::SaveReplay => ("savereplay", "Save Replay"),
            Self::SaveMap => ("savemap", "Save Map"),
            Self::Quit => ("quit", "Quit to Menu"),
            Self::QuitDesktop => ("quit-to-desktop", "Quit to Desktop"),
            Self::NextUnit => ("cycle", "Next Unit"),
            Self::Speak => ("speak", "Speak"),
            Self::EnterCommand => ("command", "Enter Command"),
            Self::ChatLog => ("chatlog", "Chat Log"),
            Self::Planning(_) => ("wbtoggle", "whiteboard^Planning Mode"),
            Self::ExecutePlan => ("wbexecuteaction", "whiteboard^Execute Action"),
            Self::ExecuteAllPlans => ("wbexecuteallactions", "whiteboard^Execute All Actions"),
            Self::DeletePlan => ("wbdeleteaction", "whiteboard^Delete Action"),
            Self::MovePlanUp => ("wbbumpupaction", "whiteboard^Move Action Up"),
            Self::MovePlanDown => ("wbbumpdownaction", "whiteboard^Move Action Down"),
            Self::ShowEnemyMoves => ("showenemymoves", "Show Enemy Moves"),
            Self::BestEnemyMoves => ("bestenemymoves", "Best Possible Enemy Moves"),
            Self::DelayShroud(_) => ("delayshroud", "Delay Shroud Updates"),
            Self::UpdateShroud => ("updateshroud", "Update Shroud Now"),
            Self::LabelSettings => ("label_settings", "Show/Hide Labels"),
            Self::Recruit | Self::RecruitAt(_) => ("recruit", "Recruit"),
            Self::Recall | Self::RecallAt(_) => ("recall", "Recall"),
            Self::Describe(_) => ("describeunit", "Unit Type Description"),
            Self::Rename(_) => ("renameunit", "Rename Unit"),
            Self::ChangeSide(_) => ("changeside", "Change Side (Debug!)"),
            Self::CreateUnit(_) => ("createunit", "Create Unit (Debug!)"),
            Self::KillUnit(_) => ("killunit", "Kill Unit (Debug!)"),
            Self::TeleportUnit(_) => ("teleportunit", "Teleport Unit (Debug!)"),
            Self::Disband => ("", "Dismiss veteran"),
            Self::Undo => ("undo", "Undo"),
            Self::Redo => ("redo", "Redo"),
            Self::Dialog(dialog) => (match dialog {
                BattleDialog::Achievements => "achievements",
                BattleDialog::Preferences => "preferences",
                BattleDialog::Help => "help",
                BattleDialog::Load => "load",
            }, dialog.label()),
            Self::ZoomIn => ("zoomin", "Zoom In"),
            Self::ZoomOut => ("zoomout", "Zoom Out"),
            Self::ZoomDefault => ("zoomdefault", "Default Zoom"),
            Self::DescribeTerrain(_) => ("describeterrain", "Terrain Description"),
            Self::SetLabel(_) => ("labelterrain", "Set Label"),
            Self::ClearLabels => ("clearlabels", "Clear Labels"),
        }
    }
}
#[derive(Default)]
pub(super) struct State {
    open: Option<Group>,
    cursor: Option<usize>,
    keyboard_focus: bool,
    first: usize,
    pressed_button: Option<Group>,
    pressed_row: bool,
    last_pointer: Option<Vec2>,
    context_target: Vec2,
    submenu_anchor: Vec2,
    right_pressed_on_map: bool,
}
pub(super) struct Response {
    pub handled: bool,
    pub command: Option<Command>,
}

fn geometry(w: f32, h: f32) -> ([Rect; 2], f32, bool) {
    let s = (w / 800.0).min(h / 600.0).clamp(0.0, 1.0);
    let compact = w < 1024.0;
    let width = if compact { 55.0 * s } else { 100.0 * s };
    (
        [
            Rect::new(0.0, s, width, 22.0 * s),
            Rect::new(width, s, width, 22.0 * s),
        ],
        s,
        compact,
    )
}

pub(super) fn destination<'a>(cmd: Command, actions: impl IntoIterator<Item = &'a Action>, near: Option<Hex>) -> Option<Hex> {
    actions
        .into_iter()
        .filter_map(|action| match (cmd, action) {
            (Command::Recruit, Action::Recruit { to, .. })
            | (Command::Recall, Action::Recall { to, .. }) => Some(*to),
            _ => None,
        })
        .min_by_key(|hex| (near.map_or(0, |near| near.distance(*hex)), hex.x, hex.y))
}

pub(super) fn next_unit(view: &Observation, selected: Option<Hex>) -> Option<Hex> {
    let mut units = view
        .units
        .iter()
        .filter(|u| u.side == view.side && u.moves_left.unwrap_or(0) > 0)
        .map(|u| u.position);
    let first = units.next()?;
    let Some(current) = selected else {
        return Some(first);
    };
    let mut past = first == current;
    for hex in units {
        if past {
            return Some(hex);
        }
        past = hex == current;
    }
    Some(first)
}

pub(super) fn context_castle_commands(commands: &mut Vec<Command>, target: Hex,
    session: &rustnoth_gui::session::Session<'_>) -> Option<Vec<Action>> {
    if let Some((to, offers)) = session.leader_recruitment(target) {
        castle_commands(commands, to, &offers);
        Some(offers)
    } else {
        castle_commands(commands, target, session.castle_entries());
        None
    }
}

pub(super) fn castle_commands<'a>(commands: &mut Vec<Command>, target: Hex,
    actions: impl IntoIterator<Item = &'a Action> + Clone) {
    if actions.clone().into_iter().any(|action| matches!(action, Action::Recruit { to, .. } if *to == target)) {
        commands.push(Command::RecruitAt(target));
    }
    if actions.into_iter().any(|action| matches!(action, Action::Recall { to, .. } if *to == target)) {
        commands.push(Command::RecallAt(target));
    }
}

pub(super) fn empty_recall_commands(commands: &mut Vec<Command>, target: Option<Hex>, sites: &std::collections::BTreeSet<Hex>) {
    commands.push(Command::Recall);
    if let Some(at) = target.filter(|at| sites.contains(at)) {
        commands.push(Command::RecallAt(at));
    }
}

// menu_handler::current_unit prefers the visible unit beneath the pointer.
pub(super) fn described_unit(hovered: Option<Hex>, selected: Option<Hex>,
    visible: impl Fn(Hex) -> bool) -> Option<Hex> {
    [hovered, selected].into_iter().flatten().find(|hex| visible(*hex))
}

pub(super) fn terrain_command(hovered: Option<Hex>, tiles: &[engine_lite::observation::ObservedTile]) -> Option<Command> {
    let at = hovered?;
    crate::render::terrain_for_report(tiles, at).map(|_| Command::DescribeTerrain(at))
}

pub(super) fn unit_shortcut(described: Option<Hex>, down: impl Fn(KeyCode) -> bool) -> Option<Command> {
    use KeyCode::*;
    if [LeftControl, RightControl, LeftAlt, RightAlt, LeftSuper, RightSuper].into_iter().any(&down) {
        None
    } else if down(LeftShift) || down(RightShift) {
        Some(Command::Disband)
    } else {
        described.map(Command::Describe)
    }
}

pub(super) fn available<'a>(objectives: bool, units: bool, can_cycle: bool,
    actions: impl IntoIterator<Item = &'a Action> + Clone) -> Vec<Command> {
    let mut commands = Vec::new();
    if objectives {
        commands.push(Command::Objectives)
    }
    commands.push(Command::Dialog(BattleDialog::Achievements));
    commands.push(Command::StatusTable);
    commands.push(Command::Statistics);
    if units { commands.push(Command::UnitList); }
    commands.extend([
        Command::Dialog(BattleDialog::Load),
        Command::Turns(Mode::Load),
        Command::Turns(Mode::Replay),
        Command::Save,
        Command::SaveReplay,
        Command::SaveMap,
        Command::ChatLog,
        Command::Dialog(BattleDialog::Preferences),
        Command::Dialog(BattleDialog::Help),
        Command::Quit,
        Command::QuitDesktop,
    ]);
    if can_cycle {
        commands.push(Command::NextUnit)
    }
    commands.push(Command::Speak);
    commands.push(Command::EnterCommand);
    for c in [Command::Recruit, Command::Recall] {
        if destination(c, actions.clone(), None).is_some() {
            commands.push(c)
        }
    }
    commands
}
pub(super) fn enemy_moves_hotkey() -> bool {
    command_hotkey(KeyCode::V)
}

pub(super) fn command_hotkey(key: KeyCode) -> bool {
    let modifier = if cfg!(target_os = "macos") {
        is_key_down(KeyCode::LeftSuper) || is_key_down(KeyCode::RightSuper)
    } else {
        is_key_down(KeyCode::LeftControl) || is_key_down(KeyCode::RightControl)
    };
    let other = if cfg!(target_os = "macos") { [KeyCode::LeftControl, KeyCode::RightControl] }
        else { [KeyCode::LeftSuper, KeyCode::RightSuper] };
    modifier && !other.into_iter().any(is_key_down) && is_key_pressed(key)
        && ![KeyCode::LeftShift, KeyCode::RightShift, KeyCode::LeftAlt, KeyCode::RightAlt].into_iter().any(is_key_down)
}

pub(super) fn zoom_hotkey() -> Option<Command> {
    use KeyCode::*;
    if [LeftControl, RightControl, LeftAlt, RightAlt, LeftSuper, RightSuper].into_iter().any(is_key_down) {
        return None;
    }
    if [Equal, KpAdd, KpEqual].into_iter().any(is_key_pressed) {
        Some(Command::ZoomIn)
    } else if !is_key_down(LeftShift) && !is_key_down(RightShift)
        && [Minus, KpSubtract].into_iter().any(is_key_pressed) {
        Some(Command::ZoomOut)
    } else {
        None
    }
}

pub(super) fn order_shortcut(commands: &[Command], pressed: impl Fn(KeyCode) -> bool,
    down: impl Fn(KeyCode) -> bool) -> Option<Command> {
    use KeyCode::*;
    let ctrl = down(LeftControl) || down(RightControl);
    let cmd = down(LeftSuper) || down(RightSuper);
    let alt = down(LeftAlt) || down(RightAlt);
    let shift = down(LeftShift) || down(RightShift);
    let command_mod = if cfg!(target_os = "macos") { cmd && !ctrl } else { ctrl && !cmd };
    let plain = !shift && !alt && !ctrl && !cmd;
    if shift && !alt && !ctrl && !cmd {
        let debug = commands.iter().copied().find(|command| match command {
            Command::CreateUnit(_) => pressed(C),
            Command::ChangeSide(_) => pressed(U),
            Command::KillUnit(_) => pressed(K),
            Command::TeleportUnit(_) => pressed(T),
            _ => false,
        });
        if debug.is_some() { return debug; }
    }
    let order = if pressed(M) && !shift && (!ctrl && !cmd || command_mod && !alt) {
        Command::Speak
    } else if !shift && alt && !ctrl && !cmd && pressed(C) {
        Command::ChatLog
    } else if plain && pressed(T) {
        return commands.iter().copied().find(|c| matches!(c, Command::ContinueMove(..)));
    } else if plain && pressed(P) {
        *commands.iter().find(|c| matches!(c, Command::Planning(_)))?
    } else if plain && pressed(Y) {
        Command::ExecutePlan
    } else if !shift && !alt && ctrl && !cmd && pressed(Y) {
        Command::ExecuteAllPlans
    } else if plain && pressed(H) {
        Command::DeletePlan
    } else if plain && pressed(PageUp) {
        Command::MovePlanUp
    } else if plain && pressed(PageDown) {
        Command::MovePlanDown
    } else if shift && !alt && !ctrl && !cmd && pressed(S) {
        Command::UpdateShroud
    } else if plain && pressed(N) {
        Command::NextUnit
    } else if !shift && !alt && !ctrl && !cmd && pressed(U) {
        Command::Undo
    } else if !shift && !alt && !ctrl && !cmd && pressed(R) {
        Command::Redo
    } else if !shift && !alt && command_mod && pressed(N) {
        return commands.iter().copied().find(|c| matches!(c, Command::Rename(_)));
    } else if !shift && !alt && command_mod && pressed(R) {
        Command::Recruit
    } else if !shift && alt && !ctrl && !cmd && pressed(S) {
        Command::StatusTable
    } else if !shift && !alt && !ctrl && !cmd && pressed(S) {
        Command::Statistics
    } else if !shift && alt && !ctrl && !cmd && pressed(R) {
        Command::Recall
    } else {
        return None;
    };
    commands.contains(&order).then_some(order)
}

fn items(group: Group, commands: &[Command]) -> Vec<Command> {
    let mut entries: Vec<_> = commands
        .iter()
        .copied()
        .filter(|c| match group {
            Group::Menu => matches!(c, Command::Objectives | Command::Dialog(_) | Command::StatusTable | Command::Statistics | Command::UnitList | Command::Turns(_) | Command::Save | Command::SaveReplay | Command::SaveMap | Command::ChatLog | Command::Quit | Command::QuitDesktop),
            Group::Turns(mode) => *c == Command::SaveLoadHelp || matches!(c, Command::GoTurn(m, _) if *m == mode),
            Group::Actions => matches!(c, Command::Planning(_) | Command::ExecutePlan | Command::ExecuteAllPlans | Command::DeletePlan | Command::NextUnit | Command::Speak | Command::EnterCommand | Command::Recruit | Command::Recall | Command::Undo | Command::Redo | Command::ShowEnemyMoves | Command::BestEnemyMoves | Command::DelayShroud(_) | Command::UpdateShroud | Command::LabelSettings),
            Group::Context => matches!(c, Command::ContinueMove(..) | Command::ExecutePlan | Command::DeletePlan
                | Command::MovePlanUp | Command::MovePlanDown | Command::Undo | Command::Redo | Command::DescribeTerrain(_)
                | Command::Describe(_) | Command::Rename(_) | Command::ChangeSide(_) | Command::CreateUnit(_)
                | Command::KillUnit(_) | Command::TeleportUnit(_) | Command::RecruitAt(_) | Command::RecallAt(_)
                | Command::Scenario(_, _) | Command::SetLabel(_) | Command::ClearLabels),
        })
        .collect();
    if group == Group::Context {
        entries.extend(Command::ZOOM);
        entries.sort_by_key(|c| match c {
            Command::ContinueMove(..) => -2,
            Command::RecruitAt(_) => -1, Command::RecallAt(_) => 0, Command::Scenario(_, _) => 1, Command::Undo | Command::Redo => 2,
            Command::ExecutePlan => 3, Command::DeletePlan => 4,
            Command::MovePlanUp => 5, Command::MovePlanDown => 6,
            Command::DescribeTerrain(_) => 7, Command::Describe(_) => 8,
            Command::Rename(_) => 9, Command::CreateUnit(_) => 11, Command::ChangeSide(_) => 12, Command::KillUnit(_) => 13,
            Command::TeleportUnit(_) => 14, Command::SetLabel(_) => 15, Command::ClearLabels => 16, _ => 10,
        });
        entries.extend(commands.iter().copied().filter(|c| matches!(c, Command::DelayShroud(_) | Command::UpdateShroud)));
    } else if group == Group::Actions {
        entries.sort_by_key(|c| match c {
            Command::Undo | Command::Redo => 0, Command::ExecuteAllPlans => 1, Command::ExecutePlan => 2,
            Command::DeletePlan => 3, Command::Planning(_) => 4, Command::NextUnit => 5, Command::Speak => 6,
            Command::Recruit => 7, Command::Recall => 8, Command::DelayShroud(_) => 9,
            Command::UpdateShroud => 10, Command::LabelSettings => 11, Command::EnterCommand => u8::MAX, _ => 8,
        });
    }
    entries
}
impl State {
    pub fn needs_turn_entries(&self) -> bool {
        matches!(self.open, Some(Group::Menu | Group::Turns(_)))
    }
    pub fn vertical_edge_scroll(&self, pointer: Vec2, canvas: Vec2, threshold: f32) -> i32 {
        // Macroquad's initial position is (0, 0) until the first pointer event.
        if self.open.is_some() || pointer == Vec2::ZERO || pointer.x < 0.0 || pointer.x >= canvas.x
            || pointer.y < 0.0 || pointer.y >= canvas.y
        {
            return 0;
        }
        let direction = (pointer.y < threshold) as i32 - (pointer.y > canvas.y - threshold) as i32;
        if direction != 0 && geometry(canvas.x, canvas.y).0.iter().any(|b| b.contains(pointer)) {
            return 0;
        }
        direction
    }

    pub fn target_point(&self, pointer: [f32; 2]) -> [f32; 2] {
        if self.open == Some(Group::Context) { self.context_target.to_array() } else { pointer }
    }

    fn anchor(&self, group: Group, buttons: [Rect; 2], s: f32) -> Vec2 {
        match group {
            Group::Menu => vec2(buttons[0].x + s, buttons[0].bottom() + s),
            Group::Actions => vec2(buttons[1].x + s, buttons[1].bottom() + s),
            Group::Context => self.context_target,
            Group::Turns(_) => self.submenu_anchor,
        }
    }

    fn reset_focus(&mut self, pointer: Vec2) {
        self.cursor = None;
        self.keyboard_focus = false;
        self.first = 0;
        self.pressed_row = false;
        self.last_pointer = Some(pointer);
    }

    fn context_click(&mut self, can_open: bool, down: bool, up: bool) -> bool {
        if down {
            self.right_pressed_on_map = can_open;
        }
        up && std::mem::take(&mut self.right_pressed_on_map) && can_open
    }

    pub fn input(&mut self, commands: &[Command], can_open_context: bool, art: &Art) -> Response {
        let canvas = vec2(screen_width(), screen_height());
        let (bounds, s, _) = geometry(canvas.x, canvas.y);
        let pointer = Vec2::from(mouse_position());
        let group_at = |p| {
            bounds
                .iter()
                .position(|r| r.contains(p))
                .map(|i| if i == 0 { Group::Menu } else { Group::Actions })
        };
        let click = is_mouse_button_pressed(MouseButton::Left);
        let release = is_mouse_button_released(MouseButton::Left);
        let open_context = self.context_click(
            can_open_context && self.open.is_none(),
            is_mouse_button_pressed(MouseButton::Right),
            is_mouse_button_released(MouseButton::Right),
        );
        let prior = self.open;
        let mut command = None;
        if prior.is_none() {
            if open_context {
                self.open = Some(Group::Context);
                self.reset_focus(pointer);
                self.context_target = pointer;
                return Response { handled: true, command: None };
            }
        }
        if click {
            self.pressed_button = group_at(pointer);
        }
        if self.pressed_button.is_some() {
            if release && let Some(group) = self.pressed_button.take() && group_at(pointer) == Some(group) {
                self.open = (prior != Some(group) && !items(group, commands).is_empty()).then_some(group);
                self.reset_focus(pointer);
            }
            return Response { handled: true, command: None };
        }
        if let Some(group) = prior {
            let options = items(group, commands);
            let layout = art.layout(&options, self.anchor(group, bounds, s), canvas, s);
            self.first = self.first.min(options.len().saturating_sub(layout.visible));
            if click { self.pressed_row = true; }
            if options.is_empty()
                || is_key_pressed(KeyCode::Escape)
                || is_mouse_button_pressed(MouseButton::Right)
            {
                self.open = None;
            } else if release && self.pressed_row {
                self.pressed_row = false;
                command = layout.row_at(pointer).and_then(|i| options.get(self.first + i)).copied();
                self.open = None;
            } else if is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter) {
                command = self.cursor.and_then(|i| options.get(i)).copied();
                self.open = None;
            } else if is_key_pressed(KeyCode::Down) || is_key_pressed(KeyCode::Up) {
                let next = if is_key_pressed(KeyCode::Down) {
                    self.cursor.map_or(0, |i| (i + 1) % options.len())
                } else {
                    (self.cursor.unwrap_or(0) + options.len() - 1) % options.len()
                };
                self.cursor = Some(next);
                self.keyboard_focus = true;
                self.first = self.first.min(next).max((next + 1).saturating_sub(layout.visible));
            } else if is_key_pressed(KeyCode::Right) && self.cursor.and_then(|i| options.get(i)).is_some_and(|c| matches!(c, Command::Turns(_))) {
                command = self.cursor.and_then(|i| options.get(i)).copied();
            } else if matches!(group, Group::Menu | Group::Actions) && (is_key_pressed(KeyCode::Right) || is_key_pressed(KeyCode::Left)) {
                let other = if group == Group::Menu {
                    Group::Actions
                } else {
                    Group::Menu
                };
                if !items(other, commands).is_empty() {
                    self.open = Some(other);
                    self.reset_focus(pointer);
                }
            } else {
                let wheel = mouse_wheel().1;
                if wheel != 0.0 && layout.visible < options.len() {
                    self.first = self.first.saturating_add_signed(-wheel.signum() as isize)
                        .min(options.len() - layout.visible);
                }
                if self.last_pointer.replace(pointer) != Some(pointer) || wheel != 0.0 {
                    self.cursor = layout.row_at(pointer).map(|i| self.first + i);
                    self.keyboard_focus = false;
                }
            }
            if let Some(Command::Turns(mode)) = command
                && let Some(row) = options.iter().position(|c| *c == Command::Turns(mode)) {
                self.submenu_anchor = if release { pointer } else { layout.submenu_anchor(row.saturating_sub(self.first)) };
                self.open = Some(Group::Turns(mode));
                self.reset_focus(pointer);
                command = None;
            }
        }
        Response {
            handled: prior.is_some(),
            command,
        }
    }

    pub fn draw(&self, art: &Art, font: Option<&Font>, commands: &[Command], default_zoom: bool) {
        let (bounds, s, compact) = geometry(screen_width(), screen_height());
        if s <= 0.0 {
            return;
        }
        let pointer = Vec2::from(mouse_position());
        art.draw_buttons(bounds, compact, s, pointer, self.pressed_button, font);
        let Some(group) = self.open else { return };
        let options = items(group, commands);
        let anchor = self.anchor(group, bounds, s);
        let layout = art.layout(&options, anchor, vec2(screen_width(), screen_height()), s);
        art.draw_popup(&options, layout, self.cursor, self.keyboard_focus, self.first, default_zoom, font);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scenario_menu_commands_keep_wml_order_after_castle_orders_and_before_undo() {
        let at = Hex { x: 3, y: 5 };
        let commands = [Command::Undo, Command::RecallAt(at), Command::Scenario(2, at),
            Command::RecruitAt(at), Command::Scenario(4, at)];
        assert_eq!(&items(Group::Context, &commands)[..5], &[Command::RecruitAt(at), Command::RecallAt(at),
            Command::Scenario(2, at), Command::Scenario(4, at), Command::Undo]);
        assert!(!items(Group::Actions, &commands).contains(&Command::Scenario(2, at)));
        assert!(!items(Group::Menu, &commands).contains(&Command::Scenario(2, at)));
    }
    #[test]
    fn show_hide_labels_follows_enemy_moves_in_actions_only() {
        let commands = [Command::LabelSettings, Command::ShowEnemyMoves];
        assert_eq!(items(Group::Actions, &commands), [Command::ShowEnemyMoves, Command::LabelSettings]);
        assert!(!items(Group::Context, &commands).contains(&Command::LabelSettings));
        assert!(!items(Group::Menu, &commands).contains(&Command::LabelSettings));
        assert_eq!(Command::LabelSettings.metadata(), ("label_settings", "Show/Hide Labels"));
    }
    #[test]
    fn the_context_menu_describes_known_terrain_at_the_reference_hex() {
        let land = Hex { x: 3, y: 2 };
        let fog = engine_lite::observation::ObservedTile {
            position: land, terrain: "Gg".into(), visible: false, village_owner: None, time_color: [0; 3],
        };
        assert_eq!(terrain_command(Some(Hex { x: 4, y: 2 }), std::slice::from_ref(&fog)), None);
        assert_eq!(terrain_command(None, std::slice::from_ref(&fog)), None);
        let entry = terrain_command(Some(land), &[fog]).unwrap();
        assert_eq!(entry, Command::DescribeTerrain(land));
        let commands = [Command::Quit, entry, Command::Describe(land)];
        assert_eq!(items(Group::Context, &commands), [entry, Command::Describe(land), Command::ZoomIn, Command::ZoomOut, Command::ZoomDefault]);
        assert!(!items(Group::Menu, &commands).contains(&entry));
        assert!(!items(Group::Actions, &commands).contains(&entry));
    }

    #[test]
    fn rename_unit_uses_the_available_context_target_and_exact_modifier() {
        use KeyCode::*;
        let at = Hex { x: 1, y: 2 };
        let rename = Command::Rename(at);
        let commands = [Command::SetLabel(at), rename, Command::Describe(at), Command::NextUnit];
        let chord = |rows: &[Command], mods: &[KeyCode]| order_shortcut(rows, |key| key == N, |key| mods.contains(&key));
        let system = if cfg!(target_os = "macos") { LeftSuper } else { LeftControl };
        assert_eq!(chord(&commands, &[system]), Some(rename));
        assert_eq!(chord(&commands, &[]), Some(Command::NextUnit));
        assert_eq!(chord(&commands, &[system, LeftShift]), None);
        assert_eq!(chord(&commands[2..], &[system]), None);
        assert_eq!(items(Group::Context, &commands), [
            Command::Describe(at), rename, Command::ZoomIn, Command::ZoomOut, Command::ZoomDefault, Command::SetLabel(at),
        ]);
        assert!(!items(Group::Actions, &commands).contains(&rename));
    }

    #[test]
    fn delayed_shroud_uses_both_native_menu_positions_and_shift_s() {
        let delay = Command::DelayShroud(true);
        let commands = [Command::UpdateShroud, delay, Command::ShowEnemyMoves];
        assert_eq!(items(Group::Actions, &commands), [Command::ShowEnemyMoves, delay, Command::UpdateShroud]);
        let mut context = Command::ZOOM.to_vec();
        context.extend([delay, Command::UpdateShroud]);
        assert_eq!(items(Group::Context, &[delay, Command::UpdateShroud]), context);
        assert!(items(Group::Menu, &commands).is_empty());
        let shortcut = |commands: &[Command], mods: &[KeyCode]| {
            order_shortcut(commands, |k| k == KeyCode::S, |k| mods.contains(&k))
        };
        assert_eq!(shortcut(&commands, &[KeyCode::LeftShift]), Some(Command::UpdateShroud));
        assert_eq!(shortcut(&commands, &[KeyCode::RightShift, KeyCode::LeftControl]), None);
        assert_eq!(shortcut(&[Command::DelayShroud(false)], &[KeyCode::LeftShift]), None);
    }

    #[test]
    fn keyboard_orders_match_available_actions_and_require_the_exact_chord() {
        use KeyCode::*;
        let available = [Command::NextUnit, Command::Recruit, Command::Recall];
        let read = |commands: &[Command], key, mods: &[KeyCode]| {
            order_shortcut(commands, |k| k == key, |k| mods.contains(&k))
        };
        let modifier = if cfg!(target_os = "macos") { RightSuper } else { RightControl };
        assert_eq!(read(&available, N, &[]), Some(Command::NextUnit));
        assert_eq!(read(&available, R, &[modifier]), Some(Command::Recruit));
        assert_eq!(read(&available, R, &[LeftAlt]), Some(Command::Recall));
        assert_eq!(read(&available, R, &[modifier, LeftAlt]), None);
        assert_eq!(read(&available, N, &[LeftShift]), None);
        assert_eq!(read(&available[..2], R, &[RightAlt]), None);
    }
    #[test]
    fn window_edges_use_the_native_threshold_and_release_over_menus() {
        let mut state = State::default();
        let canvas = vec2(1200.0, 820.0);
        let edge = |menu: &State, x, y| menu.vertical_edge_scroll(vec2(x, y), canvas, 10.0);
        assert_eq!(edge(&state, 600.0, 0.0), 1);
        assert_eq!(edge(&state, 600.0, 9.0), 1);
        assert_eq!(edge(&state, 600.0, 10.0), 0);
        assert_eq!(edge(&state, 600.0, 810.0), 0);
        assert_eq!(edge(&state, 600.0, 811.0), -1);
        assert_eq!(edge(&state, 600.0, 820.0), 0);
        assert_eq!(edge(&state, 40.0, 5.0), 0);
        assert_eq!(edge(&state, 145.0, 5.0), 0);
        assert_eq!(state.vertical_edge_scroll(vec2(600.0, 819.0), canvas, 0.0), 0);
        state.open = Some(Group::Context);
        assert_eq!(edge(&state, 600.0, 819.0), 0);
    }

    #[test]
    fn d_describes_a_visible_unit_and_only_shift_d_opens_veteran_dismissal() {
        use KeyCode::*;
        let unit = Hex { x: 3, y: 2 };
        let shortcut = |target, modifiers: &[KeyCode]| unit_shortcut(target, |key| modifiers.contains(&key));
        assert_eq!(shortcut(Some(unit), &[]), Some(Command::Describe(unit)));
        assert_eq!(shortcut(None, &[]), None);
        for target in [Some(unit), None] {
            for shift in [LeftShift, RightShift] {
                assert_eq!(shortcut(target, &[shift]), Some(Command::Disband));
            }
            for modifier in [LeftControl, RightControl, LeftAlt, RightAlt, LeftSuper, RightSuper] {
                assert_eq!(shortcut(target, &[modifier]), None);
                assert_eq!(shortcut(target, &[RightShift, modifier]), None);
            }
        }
    }

    #[test]
    fn a_context_description_keeps_the_original_target_when_the_pointer_enters_the_menu() {
        let hex = Hex { x: 2, y: 4 };
        let point = vec2(592., 309.);
        let state = State { open: Some(Group::Context), context_target: point, ..Default::default() };
        assert_eq!(state.target_point([650., 351.]), point.to_array());
        let commands = [Command::Quit, Command::Recruit, Command::Describe(hex)];
        assert_eq!(items(Group::Context, &commands), [
            Command::Describe(hex), Command::ZoomIn, Command::ZoomOut, Command::ZoomDefault,
        ]);
        assert!(!items(Group::Actions, &commands).contains(&Command::Describe(hex)));
        let selected = Hex { x: 4, y: 2 };
        assert_eq!(described_unit(Some(hex), Some(selected), |_| true), Some(hex));
        assert_eq!(described_unit(Some(hex), Some(selected), |at| at == selected), Some(selected));
        assert_eq!(described_unit(Some(hex), None, |_| false), None);
    }


    #[test]
    fn debug_unit_shortcuts_require_the_exact_chord_and_a_visible_menu_target() {
        use Command::*;
        use KeyCode::*;
        let at = Hex { x: 3, y: 1 };
        let debug = [CreateUnit(at), ChangeSide(at), KillUnit(at), TeleportUnit(at)];
        let items = items(Group::Context, &debug);
        let zoom_end = items.iter().position(|c| *c == ZoomDefault).unwrap();
        assert_eq!(&items[zoom_end+1..], &debug);
        for (key, command) in [C, U, K, T].into_iter().zip(debug) {
            let order = |commands: &[Command], modifiers: &[KeyCode]| {
                order_shortcut(commands, |k| k == key, |k| modifiers.contains(&k))
            };
            assert_eq!(order(&debug, &[LeftShift]), Some(command));
            assert_eq!(order(&debug, &[RightShift]), Some(command));
            assert_eq!(order(&debug, &[LeftShift, LeftControl]), None);
            assert_eq!(order(&debug, &[]), None);
            assert_eq!(order(&[], &[LeftShift]), None);
        }
    }

    #[test]
    fn interrupted_move_heads_the_context_menu_and_only_uses_plain_t() {
        let from = Hex { x: 2, y: 0 };
        let resume = Command::ContinueMove(from, Hex { x: 6, y: 0 });
        let commands = [Command::RecruitAt(from), Command::Describe(from), resume];
        assert_eq!(items(Group::Context, &commands)[0], resume);
        assert!(!items(Group::Actions, &commands).contains(&resume));
        assert_eq!(resume.metadata(), ("continue", "Continue Interrupted Move"));
        assert_eq!(order_shortcut(&commands, |key| key == KeyCode::T, |_| false), Some(resume));
        for modifier in [KeyCode::LeftControl, KeyCode::RightShift, KeyCode::LeftAlt, KeyCode::RightSuper] {
            assert_eq!(order_shortcut(&commands, |key| key == KeyCode::T, |key| key == modifier), None);
        }
        assert_eq!(order_shortcut(&commands[..2], |key| key == KeyCode::T, |_| false), None);
    }

    #[test]
    fn planning_keys_match_the_available_whiteboard_orders_and_native_menu_order() {
        use Command::*;
        use KeyCode::*;
        let commands = [Planning(true), DeletePlan, ExecutePlan, ExecuteAllPlans, NextUnit];
        assert_eq!(items(Group::Actions, &commands), [ExecuteAllPlans, ExecutePlan, DeletePlan, Planning(true), NextUnit]);
        assert_eq!(&items(Group::Context, &commands)[..2], [ExecutePlan, DeletePlan]);
        let key = |available: &[Command], pressed, control|
            order_shortcut(available, |k| k == pressed, |k| control && k == LeftControl);
        assert_eq!(key(&commands,P,false), Some(Planning(true)));
        assert_eq!(key(&commands,Y,false), Some(ExecutePlan));
        assert_eq!(key(&commands,Y,true), Some(ExecuteAllPlans));
        assert_eq!(key(&commands,H,false), Some(DeletePlan));
        assert_eq!(key(&[Planning(false)],Y,false), None);
    }

    #[test]
    fn right_clicked_leader_uses_the_nearest_free_hex_and_only_their_own_offers() {
        let bundle = engine_lite::scenario_bundle::Bundle::parse(br#"
[terrain_type]
string=Kh
recruit_from=yes
recruit_onto=yes
[/terrain_type]
[terrain_type]
string=Ch
recruit_onto=yes
[/terrain_type]
[units]
[unit_type]
id=Guard
hitpoints=25
cost=10
[/unit_type]
[unit_type]
id=Archer
hitpoints=20
cost=12
[/unit_type]
[/units]
[scenario]
map_data="Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv
Xv,Ch,Ch,1 Kh,Ch,Kh,Gg,Kh,Ch,Gg,2 Kh,Xv
Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv,Xv"
[side]
type=Guard
gold=100
recruit=Guard
[filter_recall]
id=first
[/filter_recall]
[unit]
type=Guard
canrecruit=yes
x,y=5,1
extra_recruit=Archer
[/unit]
[unit]
type=Guard
canrecruit=yes
x,y=7,1
[/unit]
[unit]
type=Guard
placement=recall
id=first
[/unit]
[unit]
type=Guard
placement=recall
id=second
[/unit]
[/side]
[side]
type=Guard
[/side]
[/scenario]"#).unwrap();
        let mut session = rustnoth_gui::session::Session::new(bundle.start(4, |_| unreachable!()).unwrap());
        let at = |x| Hex { x, y: 0 };
        let recruit = |x| Action::Recruit { unit_type: "Guard".into(), to: at(x) };
        let recall = |id: &str| Action::Recall { unit_id: id.into(), to: at(1) };
        assert!(session.legal_actions().contains(&Action::Recruit { unit_type: "Archer".into(), to: at(1) }));
        assert!(session.legal_actions().contains(&recall("second")));
        let mut commands = Vec::new();
        let offers = context_castle_commands(&mut commands, at(2), &session).unwrap();
        assert_eq!(commands, [Command::RecruitAt(at(1)), Command::RecallAt(at(1))]);
        assert_eq!(offers, [recruit(1), recall("first")]);
        assert!(session.leader_recruitment(at(9)).is_none());
        session.whiteboard.active = true;
        for x in [1, 3, 0] {
            assert_eq!(session.leader_recruitment(at(2)).unwrap().0, at(x));
            assert!(session.plan_recruit(recruit(x)));
        }
        commands.clear();
        assert!(context_castle_commands(&mut commands, at(2), &session).is_none());
        assert!(commands.is_empty());
        assert_eq!(session.leader_recruitment(at(6)).unwrap().0, at(7));
    }

    #[test]
    fn right_clicked_castle_only_lists_orders_for_that_hex() {
        let one = Hex { x: 8, y: 6 };
        let two = Hex { x: 8, y: 7 };
        let actions = [
            Action::Recruit { unit_type: "Mage".into(), to: one },
            Action::Recruit { unit_type: "Fighter".into(), to: one },
            Action::Recall { unit_id: "veteran".into(), to: one },
            Action::Recall { unit_id: "veteran".into(), to: two },
        ];
        let at = |hex| {
            let mut entries = vec![Command::Quit];
            castle_commands(&mut entries, hex, &actions);
            items(Group::Context, &entries)
        };
        assert_eq!(at(one), [Command::RecruitAt(one), Command::RecallAt(one), Command::ZoomIn, Command::ZoomOut, Command::ZoomDefault]);
        assert_eq!(at(two), [Command::RecallAt(two), Command::ZoomIn, Command::ZoomOut, Command::ZoomDefault]);
        assert_eq!(at(Hex { x: 1, y: 1 }), [Command::ZoomIn, Command::ZoomOut, Command::ZoomDefault]);
    }
    #[test]
    fn empty_reserves_still_offer_recall_in_actions_and_on_the_recruiting_castle() {
        let keep = Hex { x: 0, y: 0 };
        let sites = [keep].into_iter().collect();
        for (at, on_castle) in [(keep, true), (Hex { x: 2, y: 2 }, false)] {
            let mut commands = Vec::new();
            empty_recall_commands(&mut commands, Some(at), &sites);
            assert_eq!(items(Group::Actions, &commands), [Command::Recall]);
            assert_eq!(items(Group::Context, &commands).contains(&Command::RecallAt(at)), on_castle);
            assert_eq!(order_shortcut(&commands, |k| k == KeyCode::R, |k| k == KeyCode::LeftAlt), Some(Command::Recall));
        }
    }
    #[test]
    fn empty_terrain_offers_zoom_and_tutorial_undo_precedes_it_when_available() {
        let commands = [Command::Quit, Command::NextUnit, Command::Undo];
        let zoom = [Command::ZoomIn, Command::ZoomOut, Command::ZoomDefault];
        assert_eq!(items(Group::Context, &commands[..2]), zoom);
        assert_eq!(items(Group::Context, &commands), [
            Command::Undo, Command::ZoomIn, Command::ZoomOut, Command::ZoomDefault,
        ]);
        let state = State { context_target: vec2(100., 200.), ..Default::default() };
        assert_eq!(state.anchor(Group::Context, geometry(1024., 768.).0, 1.), vec2(100., 200.));
    }

    #[test]
    fn movement_undo_and_redo_follow_native_menu_order_and_unmodified_keys() {
        let commands = [Command::NextUnit, Command::Undo, Command::Redo];
        assert_eq!(items(Group::Actions, &commands), [Command::Undo, Command::Redo, Command::NextUnit]);
        assert_eq!(&items(Group::Context, &commands)[..2], &[Command::Undo, Command::Redo]);
        for (key, command) in [(KeyCode::U, Command::Undo), (KeyCode::R, Command::Redo)] {
            assert_eq!(order_shortcut(&commands, |k| k == key, |_| false), Some(command));
            assert_eq!(order_shortcut(&commands, |k| k == key, |k| k == KeyCode::LeftShift), None);
            assert_eq!(order_shortcut(&[], |k| k == key, |_| false), None);
        }
    }
    #[test]
    fn releasing_a_deselection_or_sidebar_click_does_not_open_the_context_menu() {
        let mut state = State::default();
        assert!(!state.context_click(false, true, false));
        assert!(!state.context_click(true, false, true));
        assert!(!state.context_click(true, true, false));
        assert!(!state.context_click(false, false, true));
        assert!(!state.context_click(true, true, false));
        assert!(state.context_click(true, false, true));
        assert!(!state.context_click(true, false, true));
    }
    #[test]
    fn battlefield_menu_lists_shared_dialogs_in_theme_order() {
        use BattleDialog::*;
        use Command::*;
        assert_eq!(items(Group::Menu, &available(true, true, true, &[])),
            [Objectives, Dialog(Achievements), StatusTable, Statistics, UnitList, Dialog(Load), Turns(Mode::Load), Turns(Mode::Replay), Save, SaveReplay, SaveMap, ChatLog, Dialog(Preferences), Dialog(Help), Quit, QuitDesktop]);
        assert_eq!(items(Group::Menu, &available(false, false, false, &[])),
            [Dialog(Achievements), StatusTable, Statistics, Dialog(Load), Turns(Mode::Load), Turns(Mode::Replay), Save, SaveReplay, SaveMap, ChatLog, Dialog(Preferences), Dialog(Help), Quit, QuitDesktop]);
        assert_eq!(order_shortcut(&[Statistics, StatusTable], |key| key == KeyCode::S, |_| false), Some(Statistics));
        assert_eq!(order_shortcut(&[StatusTable], |key| key == KeyCode::S, |key| key == KeyCode::LeftAlt), Some(StatusTable));
    }

    #[test]
    fn actions_only_offer_recruitment_with_a_legal_castle_destination() {
        let target = Hex { x: 3, y: 4 };
        let actions = [Action::Recruit {
            to: target,
            unit_type: "Mage".into(),
        }];
        assert_eq!(items(Group::Actions, &available(false, false, false, &[])), [Command::Speak, Command::EnterCommand]);
        assert_eq!(destination(Command::Recruit, &actions, None), Some(target));
        assert_eq!(
            items(Group::Actions, &available(true, false, false, &actions)),
            [Command::Speak, Command::Recruit, Command::EnterCommand]
        );
        assert_eq!(geometry(1024.0, 768.0).0[1].x, 100.0);
        assert_eq!(geometry(800.0, 600.0).0[1].x, 55.0);
    }
}
