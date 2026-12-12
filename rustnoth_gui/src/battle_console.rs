//! Commands from the local battlefield console in menu_events.cpp.
use crate::{render, title_screen::{WESNOTH_VERSION, locale::Locale}};
use engine_lite::observation::Observation;
use macroquad::prelude::*;
use rustnoth_gui::layout::BoardLayout;

// Like game_config::debug, the switch lasts for the running game process.
thread_local! {
    static DEBUG_MODE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn debug_enabled() -> bool {
    DEBUG_MODE.get()
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Reply {
    Text(String),
    Clear,
    Coordinates,
    TerrainCodes,
    Whiteboard,
    Save { name: String, quit: bool },
    Quit,
}

// The keys are also the names printed by :help. Keep their native alphabetical order.
const COMMANDS: &[(&str, &str, &str)] = &[
    ("clear", "", "Clear chat history."),
    ("debug", "", "Turn debug mode on."),
    ("help", "", "Available commands list and command-specific help. Use \"help all\" to include currently unavailable commands."),
    ("nodebug", "", "Turn debug mode off."),
    ("quit", "q!", "Quit game."),
    ("save", "w", "Save game."),
    ("save_quit", "wq", "Save and quit."),
    ("show_coordinates", "sc", "Toggle overlaying of x,y coordinates on hexes."),
    ("show_terrain_codes", "tc", "Toggle overlaying of terrain codes on hexes."),
    ("version", "", "Display version information."),
    ("whiteboard", "wb", "Toggle planning mode."),
];

fn find(name: &str) -> Option<(&'static str, &'static str, &'static str)> {
    COMMANDS.iter().copied().find(|(cmd, alias, _)| name == *cmd || !alias.is_empty() && name == *alias)
}

fn help(argument: &str, locale: &Locale) -> String {
    if let Some((cmd, alias, description)) = find(argument) {
        let mut text = format!("{} - {}", cmd, locale.game(description));
        if cmd == "help" {
            let usage = locale.game("[all|<command>]\n“all” = overview of all commands, <command> = name of a specific command (provides more detail)");
            text.push_str(&format!("\n{} help {usage}", locale.game("Usage:")));
        }
        if !alias.is_empty() {
            let caption = locale.game_plural("command^Alias:", "Aliases:", 1).trim_start_matches("command^");
            text.push_str(&format!("\n{caption} {alias}"));
        }
        return text;
    }
    let list = COMMANDS.iter().map(|c| c.0)
        .filter(|cmd| *cmd != "nodebug" || argument == "all" || debug_enabled())
        .collect::<Vec<_>>().join("; ");
    let overview = locale.game("Available commands $flags_description:\n$list_of_commands")
        .replace(" $flags_description", "").replace("$flags_description", "").replace("$list_of_commands", &list);
    let hint = locale.game("Type $help_command <command> for more info.").replace("$help_command", "help");
    format!("{overview}\n{hint}")
}

// Wesnoth's approximate edit distance trims matching ends, then compares up to 15 bytes.
fn typo_distance(command: &str, known: &str) -> usize {
    let (a, b) = (command.as_bytes(), known.as_bytes());
    let prefix = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[prefix..], &b[prefix..]);
    let suffix = a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[..a.len()-suffix], &b[..b.len()-suffix]);
    if a.is_empty() || b.is_empty() { return a.len() + b.len(); }
    let (a, b) = (&a[..a.len().min(15)], &b[..b.len().min(15)]);
    let (a, b) = if a.len() >= b.len() { (a, b) } else { (b, a) };
    let mut row: [usize; 16] = std::array::from_fn(|index| index);
    for (i, &x) in a.iter().enumerate() {
        let mut diagonal = i;
        row[0] = i + 1;
        for (j, &y) in b.iter().enumerate() {
            let previous = row[j+1];
            let transposed = i > 0 && j > 0 && x == b[j-1] && a[i-1] == y;
            row[j+1] = if x == y || transposed { diagonal } else { 1 + diagonal.min(previous).min(row[j]) };
            diagonal = previous;
        }
    }
    row[b.len()]
}

pub(super) fn dispatch(line: &str, locale: &Locale) -> Reply {
    let (cmd, rest) = line.trim().split_once(char::is_whitespace).unwrap_or((line.trim(), ""));
    let argument = rest.trim();
    match find(cmd).map(|c| c.0) {
        Some("clear") => Reply::Clear,
        Some("debug") => {
            DEBUG_MODE.set(true);
            Reply::Text(format!("<debug> {}", locale.game("Debug mode activated!")))
        }
        Some("nodebug") => {
            DEBUG_MODE.set(false);
            Reply::Text(format!("<nodebug> {}", locale.game("Debug mode deactivated!")))
        }
        Some("quit") => Reply::Quit,
        Some(name @ ("save" | "save_quit")) => Reply::Save { name: argument.into(), quit: name == "save_quit" },
        Some("show_coordinates") => Reply::Coordinates,
        Some("show_terrain_codes") => Reply::TerrainCodes,
        Some("whiteboard") => Reply::Whiteboard,
        Some("version") => Reply::Text(format!("<{}> {WESNOTH_VERSION}", locale.game("version"))),
        Some("help") => Reply::Text(format!("<{}> {}", locale.game("help"), help(argument.split_whitespace().next().unwrap_or(""), locale))),
        _ => {
            let proposal = COMMANDS.iter().map(|entry| entry.0).find(|known| {
                let length = known.len().min(cmd.len());
                length > 0 && typo_distance(cmd, known) * 100 / length < 34
            });
            let text = if let Some(known) = proposal {
                locale.game("Unknown command ‘$command’, did you mean ‘$command_proposal’? try $help_command for a list of available commands.")
                    .replace("$command_proposal", known)
            } else {
                locale.game("Unknown command ‘$command’, try $help_command for a list of available commands.").to_owned()
            };
            Reply::Text(format!("<help> {}", text.replace("$help_command", "help").replace("$command", cmd)))
        }
    }
}

pub(super) fn shortcut(pressed: impl Fn(KeyCode) -> bool, down: impl Fn(KeyCode) -> bool, typed: impl Iterator<Item=char>) -> bool {
    use KeyCode::*;
    let modified = [LeftControl, RightControl, LeftSuper, RightSuper, LeftAlt, RightAlt].into_iter().any(&down);
    !modified && (typed.into_iter().any(|c| c == ':') || pressed(Semicolon) && (down(LeftShift) || down(RightShift)))
}

pub(super) fn draw_hex_reports(art: &mut render::BoardArt, layout: &BoardLayout, view: &Observation) {
    let Some(labels) = &mut art.hex_reports else { return };
    if !labels.coordinates && !labels.terrain { return; }
    labels.begin();
    let viewport = render::board_viewport();
    let half = Vec2::splat(layout.tile_size() / 2.);
    unsafe { get_internal_gl().quad_gl.scissor(Some((viewport.x as i32, viewport.y as i32, viewport.width as i32, viewport.height as i32))); }
    for tile in &view.tiles {
        let center = Vec2::from(layout.tile_origin(tile.position)) + half;
        if viewport.contains(center.to_array()) {
            labels.draw(tile.position, &tile.terrain, center, art.font.as_ref());
        }
    }
    unsafe { get_internal_gl().quad_gl.scissor(None); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn debug_commands_enable_and_disable_the_local_unit_menu() {
        let locale = Locale::default();
        assert!(!debug_enabled());
        assert!(matches!(dispatch("help", &locale), Reply::Text(s) if !s.contains("nodebug")));
        assert!(matches!(dispatch("help all", &locale), Reply::Text(s) if s.contains("nodebug")));
        assert_eq!(dispatch("debug", &locale), Reply::Text("<debug> Debug mode activated!".into()));
        assert!(debug_enabled());
        assert!(matches!(dispatch("help", &locale), Reply::Text(s) if s.contains("nodebug")));
        assert_eq!(dispatch("nodebug", &locale), Reply::Text("<nodebug> Debug mode deactivated!".into()));
        assert!(!debug_enabled());
    }
    #[test]
    fn command_line_recognizes_colon_key_and_executes_wesnoth_local_commands() {
        use KeyCode::*;
        let keys = |key, mods: &[KeyCode], text: &str| shortcut(|k| k == key, |k| mods.contains(&k), text.chars());
        assert!(keys(Semicolon, &[LeftShift], ""));
        assert!(keys(Period, &[], ":"));
        assert!(!keys(Semicolon, &[], ";"));
        assert!(!keys(Semicolon, &[LeftControl, LeftShift], ":"));
        let locale = Locale::default();
        assert_eq!(dispatch("help w", &locale), Reply::Text("<help> save - Save game.\nAlias: w".into()));
        assert!(matches!(dispatch("help", &locale), Reply::Text(s) if s.contains("save_quit; show_coordinates") && s.contains("Type help <command>")));
        assert_eq!(dispatch("version", &locale), Reply::Text("<version> 1.18.8".into()));
        assert_eq!(dispatch("sc", &locale), Reply::Coordinates);
        assert_eq!(dispatch("tc", &locale), Reply::TerrainCodes);
        assert_eq!(dispatch("wb", &locale), Reply::Whiteboard);
        assert_eq!(dispatch("whiteboard", &locale), Reply::Whiteboard);
        assert_eq!(dispatch("help wb", &locale),
            Reply::Text("<help> whiteboard - Toggle planning mode.\nAlias: wb".into()));
        assert_eq!(dispatch("clear", &locale), Reply::Clear);
        assert_eq!(dispatch("wq  North bridge", &locale), Reply::Save { name:"North bridge".into(), quit:true });
        assert_eq!(dispatch("q!", &locale), Reply::Quit);
        assert!(matches!(dispatch("vesrion", &locale), Reply::Text(s) if s.contains("did you mean ‘version’")));
        assert_eq!(dispatch("nosuchcommand", &locale), Reply::Text("<help> Unknown command ‘nosuchcommand’, try help for a list of available commands.".into()));
    }
}
