//! Top-level Menu and Actions buttons from the default battlefield theme.
use crate::title_screen::BattleDialog;
use engine_lite::{fixed_match::Action, hex::Hex, observation::Observation};
use macroquad::prelude::*;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Menu,
    Actions,
    Context,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Command {
    Objectives,
    UnitList,
    Dialog(BattleDialog),
    Save,
    Quit,
    NextUnit,
    ShowEnemyMoves,
    Recruit,
    RecruitAt(Hex),
    RecallAt(Hex),
    Describe(Hex),
    Disband,
    Recall,
    Undo,
    ZoomIn,
    ZoomOut,
    ZoomDefault,
}
impl Command {
    fn label(self) -> &'static str {
        match self {
            Self::Dialog(dialog) => dialog.label(),
            Self::UnitList => "Unit List",
            Self::Objectives => "Scenario Objectives",
            Self::Save => "Save Game",
            Self::Quit => "Quit to Main Menu",
            Self::NextUnit => "Next Unit",
            Self::ShowEnemyMoves => "Show Enemy Moves",
            Self::Recruit | Self::RecruitAt(_) => "Recruit",
            Self::Recall | Self::RecallAt(_) => "Recall",
            Self::Describe(_) => "Unit Description",
            Self::Disband => "Dismiss veteran",
            Self::Undo => "Undo",
            Self::ZoomIn => "Zoom In",
            Self::ZoomOut => "Zoom Out",
            Self::ZoomDefault => "Default Zoom",
        }
    }
}
#[derive(Default)]
pub(super) struct State {
    open: Option<Group>,
    cursor: usize,
    context: Vec2,
    context_target: Vec2,
    right_pressed_on_map: bool,
}
pub(super) struct Response {
    pub handled: bool,
    pub command: Option<Command>,
}

pub(super) struct Art {
    buttons: [[Option<Texture2D>; 3]; 2],
}
impl Art {
    pub fn new(root: &Path) -> Self {
        let folder = root.join("images/buttons/button_menu");
        let buttons = ["menu_button_copper_H20", "menu_button_small_copper_H20"].map(|base| {
            ["", "-active", "-active-pressed"].map(|suffix| {
                crate::render::load_texture(&folder.join(format!("{base}{suffix}.png")), None)
            })
        });
        Self { buttons }
    }
}

fn geometry(w: f32, h: f32) -> ([Rect; 2], f32, bool) {
    let s = (w / 800.0).min(h / 600.0).clamp(0.0, 1.0);
    let compact = w < 1024.0 || h < 768.0;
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

pub(super) fn destination(cmd: Command, actions: &[Action], near: Option<Hex>) -> Option<Hex> {
    actions
        .iter()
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

pub(super) fn castle_commands(commands: &mut Vec<Command>, target: Hex, actions: &[Action]) {
    if actions.iter().any(|action| matches!(action, Action::Recruit { to, .. } if *to == target)) {
        commands.push(Command::RecruitAt(target));
    }
    if actions.iter().any(|action| matches!(action, Action::Recall { to, .. } if *to == target)) {
        commands.push(Command::RecallAt(target));
    }
}

// menu_handler::current_unit prefers the visible unit beneath the pointer.
pub(super) fn described_unit(hovered: Option<Hex>, selected: Option<Hex>,
    visible: impl Fn(Hex) -> bool) -> Option<Hex> {
    [hovered, selected].into_iter().flatten().find(|hex| visible(*hex))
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

pub(super) fn available(objectives: bool, units: bool, can_cycle: bool, actions: &[Action]) -> Vec<Command> {
    let mut commands = Vec::new();
    if objectives {
        commands.push(Command::Objectives)
    }
    commands.push(Command::Dialog(BattleDialog::Achievements));
    if units { commands.push(Command::UnitList); }
    commands.extend([
        Command::Save,
        Command::Dialog(BattleDialog::Preferences),
        Command::Dialog(BattleDialog::Help),
        Command::Quit,
    ]);
    if can_cycle {
        commands.push(Command::NextUnit)
    }
    for c in [Command::Recruit, Command::Recall] {
        if destination(c, actions, None).is_some() {
            commands.push(c)
        }
    }
    commands
}
pub(super) fn enemy_moves_hotkey() -> bool {
    let modifier = if cfg!(target_os = "macos") {
        is_key_down(KeyCode::LeftSuper) || is_key_down(KeyCode::RightSuper)
    } else {
        is_key_down(KeyCode::LeftControl) || is_key_down(KeyCode::RightControl)
    };
    modifier && is_key_pressed(KeyCode::V)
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
    let recruit_mod = if cfg!(target_os = "macos") { cmd && !ctrl } else { ctrl && !cmd };
    let order = if !shift && !alt && !ctrl && !cmd && pressed(N) {
        Command::NextUnit
    } else if !shift && !alt && recruit_mod && pressed(R) {
        Command::Recruit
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
            Group::Menu => matches!(c, Command::Objectives | Command::Dialog(_) | Command::UnitList | Command::Save | Command::Quit),
            Group::Actions => matches!(c, Command::NextUnit | Command::Recruit | Command::Recall | Command::Undo | Command::ShowEnemyMoves),
            Group::Context => matches!(c, Command::Undo | Command::Describe(_) | Command::RecruitAt(_) | Command::RecallAt(_)),
        })
        .collect();
    if group == Group::Context {
        entries.extend([Command::ZoomIn, Command::ZoomOut, Command::ZoomDefault]);
    }
    entries
}
fn row(button: Rect, i: usize, scale: f32) -> Rect {
    Rect::new(
        button.x,
        button.bottom() + i as f32 * 27.0 * scale,
        192.0 * scale,
        27.0 * scale,
    )
}

impl State {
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

    fn anchor(&self, group: Group, buttons: [Rect; 2]) -> Rect {
        match group {
            Group::Menu => buttons[0],
            Group::Actions => buttons[1],
            Group::Context => Rect::new(self.context.x, self.context.y, 0.0, 0.0),
        }
    }

    fn context_click(&mut self, can_open: bool, down: bool, up: bool) -> bool {
        if down {
            self.right_pressed_on_map = can_open;
        }
        up && std::mem::take(&mut self.right_pressed_on_map) && can_open
    }

    pub fn input(&mut self, commands: &[Command], can_open_context: bool) -> Response {
        let (bounds, s, _) = geometry(screen_width(), screen_height());
        let pointer = Vec2::from(mouse_position());
        let group_at = |p| {
            bounds
                .iter()
                .position(|r| r.contains(p))
                .map(|i| if i == 0 { Group::Menu } else { Group::Actions })
        };
        let click = is_mouse_button_pressed(MouseButton::Left);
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
                self.cursor = 0;
                self.context_target = pointer;
                let height = items(Group::Context, commands).len() as f32 * 27.0 * s;
                self.context = vec2(pointer.x.min(screen_width() - 192.0 * s), pointer.y.min(screen_height() - height));
                return Response { handled: true, command: None };
            }
            if commands.contains(&Command::Undo) && is_key_pressed(KeyCode::U) && ![
                KeyCode::LeftAlt, KeyCode::RightAlt, KeyCode::LeftControl, KeyCode::RightControl,
                KeyCode::LeftShift, KeyCode::RightShift, KeyCode::LeftSuper, KeyCode::RightSuper,
            ].into_iter().any(is_key_down) {
                return Response { handled: true, command: Some(Command::Undo) };
            }
        }
        if click && let Some(group) = group_at(pointer) {
            self.open =
                (prior != Some(group) && !items(group, commands).is_empty()).then_some(group);
            self.cursor = 0;
            return Response {
                handled: true,
                command: None,
            };
        }
        if let Some(group) = prior {
            let options = items(group, commands);
            let button = self.anchor(group, bounds);
            if options.is_empty()
                || is_key_pressed(KeyCode::Escape)
                || is_mouse_button_pressed(MouseButton::Right)
            {
                self.open = None;
            } else if click {
                command = options
                    .iter()
                    .enumerate()
                    .find(|(i, _)| row(button, *i, s).contains(pointer))
                    .map(|(_, c)| *c);
                self.open = None;
            } else if is_key_pressed(KeyCode::Enter) {
                command = options.get(self.cursor).copied();
                self.open = None;
            } else if is_key_pressed(KeyCode::Down) {
                self.cursor = (self.cursor + 1) % options.len();
            } else if is_key_pressed(KeyCode::Up) {
                self.cursor = (self.cursor + options.len() - 1) % options.len();
            } else if group != Group::Context && (is_key_pressed(KeyCode::Right) || is_key_pressed(KeyCode::Left)) {
                let other = if group == Group::Menu {
                    Group::Actions
                } else {
                    Group::Menu
                };
                if !items(other, commands).is_empty() {
                    self.open = Some(other);
                    self.cursor = 0;
                }
            }
        }
        Response {
            handled: prior.is_some(),
            command,
        }
    }

    pub fn draw(&self, art: &Art, font: Option<&Font>, commands: &[Command]) {
        let (bounds, s, compact) = geometry(screen_width(), screen_height());
        if s <= 0.0 {
            return;
        }
        let pointer = Vec2::from(mouse_position());
        let text = |caption: &str, r: Rect, centered: bool, color: Color| {
            let size = (15.0 * s).round().max(1.0) as u16;
            let metrics = measure_text(caption, font, size, 1.0);
            let x = if centered {
                r.center().x - metrics.width / 2.0
            } else {
                r.x + 10.0 * s
            };
            draw_text_ex(
                caption,
                x.round(),
                (r.center().y + metrics.offset_y - metrics.height / 2.0).round(),
                TextParams {
                    font,
                    font_size: size,
                    color,
                    ..Default::default()
                },
            );
        };
        let draw_row = |cmd: Command, r: Rect, focus: bool| {
            let color = if focus { Color::from_rgba(52, 75, 92, 255) } else { Color::from_rgba(30, 31, 32, 252) };
            draw_rectangle(r.x, r.y, r.w, r.h, color);
            draw_rectangle_lines(r.x, r.y, r.w, r.h, 1.0, Color::from_rgba(100, 82, 52, 255));
            text(cmd.label(), r, false, WHITE);
        };
        for (i, (group, name)) in [(Group::Menu, "Menu"), (Group::Actions, "Actions")]
            .into_iter()
            .enumerate()
        {
            let r = bounds[i];
            let state = if self.open == Some(group) {
                2
            } else {
                usize::from(r.contains(pointer))
            };
            if let Some(tex) = &art.buttons[usize::from(compact)][state] {
                draw_texture_ex(
                    tex,
                    r.x,
                    r.y,
                    WHITE,
                    DrawTextureParams {
                        dest_size: Some(r.size()),
                        ..Default::default()
                    },
                );
            }
            text(name, r, true, Color::from_rgba(239, 224, 184, 255));
        }
        if let Some(group) = self.open {
            let r = self.anchor(group, bounds);
            for (j, cmd) in items(group, commands).iter().enumerate() {
                let r = row(r, j, s);
                let focus = r.contains(pointer) || self.cursor == j;
                draw_row(*cmd, r, focus);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
    fn empty_terrain_offers_zoom_and_tutorial_undo_precedes_it_when_available() {
        let commands = [Command::Quit, Command::NextUnit, Command::Undo];
        let zoom = [Command::ZoomIn, Command::ZoomOut, Command::ZoomDefault];
        assert_eq!(items(Group::Context, &commands[..2]), zoom);
        assert_eq!(items(Group::Context, &commands), [
            Command::Undo, Command::ZoomIn, Command::ZoomOut, Command::ZoomDefault,
        ]);
        let state = State { context: vec2(100., 200.), ..Default::default() };
        let row = row(state.anchor(Group::Context, geometry(1024., 768.).0), 0, 1.);
        assert_eq!(row, Rect::new(100., 200., 192., 27.));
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
            [Objectives, Dialog(Achievements), UnitList, Save, Dialog(Preferences), Dialog(Help), Quit]);
        assert_eq!(items(Group::Menu, &available(false, false, false, &[])),
            [Dialog(Achievements), Save, Dialog(Preferences), Dialog(Help), Quit]);
    }

    #[test]
    fn actions_only_offer_recruitment_with_a_legal_castle_destination() {
        let target = Hex { x: 3, y: 4 };
        let actions = [Action::Recruit {
            to: target,
            unit_type: "Mage".into(),
        }];
        assert!(items(Group::Actions, &available(false, false, false, &[])).is_empty());
        assert_eq!(destination(Command::Recruit, &actions, None), Some(target));
        assert_eq!(
            items(Group::Actions, &available(true, false, false, &actions)),
            [Command::Recruit]
        );
        assert_eq!(geometry(1024.0, 768.0).0[1].x, 100.0);
        assert_eq!(geometry(800.0, 600.0).0[1].x, 55.0);
    }
}
