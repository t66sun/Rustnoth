//! Top-level Menu and Actions buttons from the default battlefield theme.
use engine_lite::{fixed_match::Action, hex::Hex, observation::Observation};
use macroquad::prelude::*;
mod popup;
pub(super) use popup::Art;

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
    Save,
    Quit,
    NextUnit,
    ShowEnemyMoves,
    Recruit,
    RecruitAt(Hex),
    Describe(Hex),
    Disband,
    Recall,
    Undo,
}
impl Command {
    // The installed hotkeys.cfg and action images use these command IDs.
    // The descriptions are msgids in the wesnoth-lib translation catalog.
    fn metadata(self) -> (&'static str, &'static str) {
        match self {
            Self::UnitList => ("unitlist", "Unit List"),
            Self::Objectives => ("objectives", "Objectives"),
            Self::Save => ("save", "Save Game"),
            Self::Quit => ("quit", "Quit to Menu"),
            Self::NextUnit => ("cycle", "Next Unit"),
            Self::ShowEnemyMoves => ("showenemymoves", "Show Enemy Moves"),
            Self::Recruit | Self::RecruitAt(_) => ("recruit", "Recruit"),
            Self::Recall => ("recall", "Recall"),
            Self::Describe(_) => ("describeunit", "Unit Type Description"),
            Self::Disband => ("", "Dismiss veteran"),
            Self::Undo => ("undo", "Undo"),
        }
    }
}
#[derive(Default)]
pub(super) struct State {
    open: Option<Group>,
    recruit_at: Option<(Hex, Vec2)>,
    cursor: Option<usize>,
    keyboard_focus: bool,
    first: usize,
    pressed_button: Option<Group>,
    pressed_row: bool,
    last_pointer: Option<Vec2>,
    context_target: Vec2,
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

pub(super) fn available(objectives: bool, units: bool, actions: &[Action]) -> Vec<Command> {
    let mut commands = Vec::new();
    if objectives {
        commands.push(Command::Objectives)
    }
    commands.push(Command::Quit);
    if units {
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

fn items(group: Group, commands: &[Command]) -> Vec<Command> {
    commands
        .iter()
        .copied()
        .filter(|c| match group {
            Group::Menu => matches!(c, Command::Objectives | Command::UnitList | Command::Save | Command::Quit),
            Group::Actions => matches!(c, Command::NextUnit | Command::Recruit | Command::Recall | Command::Undo | Command::ShowEnemyMoves),
            Group::Context => matches!(c, Command::Undo | Command::Describe(_) | Command::RecruitAt(_)),
        })
        .collect()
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

    fn anchor(&self, group: Group, buttons: [Rect; 2], s: f32) -> Vec2 {
        match group {
            Group::Menu => vec2(buttons[0].x + s, buttons[0].bottom() + s),
            Group::Actions => vec2(buttons[1].x + s, buttons[1].bottom() + s),
            Group::Context => self.context_target,
        }
    }

    fn reset_focus(&mut self, pointer: Vec2) {
        self.cursor = None;
        self.keyboard_focus = false;
        self.first = 0;
        self.pressed_row = false;
        self.last_pointer = Some(pointer);
    }

    pub fn open_recruit_at(&mut self, hex: Hex, pointer: Vec2, actions: &[Action]) {
        self.recruit_at = actions.iter().any(|a| matches!(a, Action::Recruit { to, .. } if *to == hex))
            .then_some((hex, pointer));
    }

    pub fn input(&mut self, commands: &[Command], art: &Art) -> Response {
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
        if let Some((hex, anchor)) = self.recruit_at {
            let option = Command::RecruitAt(hex);
            let layout = art.layout(&[option], anchor, canvas, s);
            if click { self.pressed_row = true; }
            let choose = self.pressed_row && release && layout.row_at(pointer).is_some()
                || is_key_pressed(KeyCode::Enter);
            if choose || release && self.pressed_row || is_key_pressed(KeyCode::Escape) || is_mouse_button_pressed(MouseButton::Right) {
                self.recruit_at = None;
                self.pressed_row = false;
            }
            return Response { handled: true, command: choose.then_some(option) };
        }
        let prior = self.open;
        let mut command = None;
        if prior.is_none() {
            if is_mouse_button_pressed(MouseButton::Right) && crate::render::board_viewport().contains(pointer.to_array())
                && !items(Group::Context, commands).is_empty() {
                self.open = Some(Group::Context);
                self.reset_focus(pointer);
                self.context_target = pointer;
                return Response { handled: true, command: None };
            }
            if commands.contains(&Command::Undo) && is_key_pressed(KeyCode::U) && ![
                KeyCode::LeftAlt, KeyCode::RightAlt, KeyCode::LeftControl, KeyCode::RightControl,
                KeyCode::LeftShift, KeyCode::RightShift, KeyCode::LeftSuper, KeyCode::RightSuper,
            ].into_iter().any(is_key_down) {
                return Response { handled: true, command: Some(Command::Undo) };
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
            } else if group != Group::Context && (is_key_pressed(KeyCode::Right) || is_key_pressed(KeyCode::Left)) {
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
        art.draw_buttons(bounds, compact, s, pointer, self.pressed_button, font);
        let (options, anchor, focus, first) = if let Some((hex, anchor)) = self.recruit_at {
            (vec![Command::RecruitAt(hex)], anchor, None, 0)
        } else if let Some(group) = self.open {
            (items(group, commands), self.anchor(group, bounds, s), self.cursor, self.first)
        } else {
            return;
        };
        let layout = art.layout(&options, anchor, vec2(screen_width(), screen_height()), s);
        let focus = if self.recruit_at.is_some() { layout.row_at(pointer) } else { focus };
        art.draw_popup(&options, layout, focus, self.keyboard_focus, first, font);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert_eq!(items(Group::Context, &commands), [Command::Describe(hex)]);
        assert!(!items(Group::Actions, &commands).contains(&Command::Describe(hex)));
        let selected = Hex { x: 4, y: 2 };
        assert_eq!(described_unit(Some(hex), Some(selected), |_| true), Some(hex));
        assert_eq!(described_unit(Some(hex), Some(selected), |at| at == selected), Some(selected));
        assert_eq!(described_unit(Some(hex), None, |_| false), None);
    }

    #[test]
    fn recruit_context_uses_the_clicked_castle_hex() {
        let mut state = State::default();
        let target = Hex { x: 8, y: 6 };
        let actions = [Action::Recruit { unit_type: "Elvish Fighter".into(), to: target }];
        state.open_recruit_at(Hex { x: 7, y: 6 }, Vec2::ZERO, &actions);
        assert!(state.recruit_at.is_none());
        state.open_recruit_at(target, Vec2::ZERO, &actions);
        assert_eq!(state.recruit_at.unwrap().0, target);
    }
    #[test]
    fn tutorial_context_menu_offers_only_the_available_undo() {
        let commands = [Command::Quit, Command::NextUnit, Command::Undo];
        assert_eq!(items(Group::Context, &commands), [Command::Undo]);
        assert!(items(Group::Context, &commands[..2]).is_empty());
        let state = State { context_target: vec2(100., 200.), ..Default::default() };
        assert_eq!(state.anchor(Group::Context, geometry(1024., 768.).0, 1.), vec2(100., 200.));
    }
    #[test]
    fn actions_only_offer_recruitment_with_a_legal_castle_destination() {
        let target = Hex { x: 3, y: 4 };
        let actions = [Action::Recruit {
            to: target,
            unit_type: "Mage".into(),
        }];
        assert_eq!(available(false, false, &[]), [Command::Quit]);
        assert_eq!(destination(Command::Recruit, &actions, None), Some(target));
        assert_eq!(
            items(Group::Actions, &available(true, false, &actions)),
            [Command::Recruit]
        );
        assert_eq!(geometry(1024.0, 768.0).0[1].x, 100.0);
        assert_eq!(geometry(800.0, 600.0).0[1].x, 55.0);
    }
}
