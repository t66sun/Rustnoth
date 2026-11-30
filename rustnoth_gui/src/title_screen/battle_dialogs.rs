//! Battle entry points for dialogs shared with the title screen.
use super::{achievements, hotkeys, locale::Locale, preferences, Command, DialogArt};
use crate::{dialog::Backdrop, BoardData};
use engine_lite::observation::Observation;
use macroquad::prelude::*;
use std::{error::Error, io, path::Path};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BattleDialog { Achievements, Load, Preferences, Help }

impl BattleDialog {
    pub fn label(self) -> &'static str {
        match self {
            Self::Achievements => Command::Achievements.label(),
            Self::Load => "Load Game",
            Self::Preferences => Command::Preferences.label(),
            Self::Help => Command::Help.label(),
        }
    }
}

pub(crate) struct BattleDialogs {
    bindings: io::Result<hotkeys::Bindings>,
}

impl BattleDialogs {
    pub fn new(root: &Path) -> Self {
        Self { bindings: hotkeys::Bindings::load(root) }
    }

    pub fn shortcut(&self) -> Option<BattleDialog> {
        let keys = self.bindings.as_ref().ok()?;
        Self::bound_dialog(keys, &hotkeys::pressed()?)
    }

    pub fn displayed_shortcuts(&self) -> impl Iterator<Item = (&'static str, String)> + '_ {
        self.bindings.as_ref().ok().into_iter().flat_map(|keys| {
            hotkeys::ACTIONS.iter().enumerate().map(|(index, &(_, id, _))| {
                let mut shortcut = keys.display(index);
                if cfg!(windows) && id == "quit-to-desktop" && !shortcut.split(", ").any(|key| key == "Alt+F4") {
                    if !shortcut.is_empty() { shortcut.push_str(", "); }
                    shortcut.push_str("Alt+F4");
                }
                (id, shortcut)
            })
        })
    }

    pub fn quit_shortcut(&self) -> Option<crate::quit::Destination> {
        Self::bound_quit(self.bindings.as_ref().ok()?, &hotkeys::pressed()?)
    }

    fn bound_quit(keys: &hotkeys::Bindings, pressed: &str) -> Option<crate::quit::Destination> {
        use crate::quit::Destination;
        if keys.shortcut(pressed, &[Command::Quit]) == Some(Command::Quit) {
            Some(Destination::Desktop)
        } else if pressed == if cfg!(target_os = "macos") { "Cmd+W" } else { "Ctrl+W" } {
            Some(Destination::Title)
        } else { None }
    }

    fn bound_dialog(keys: &hotkeys::Bindings, pressed: &str) -> Option<BattleDialog> {
        match keys.shortcut(pressed, &[Command::Achievements, Command::Load, Command::Preferences, Command::Help])? {
            Command::Achievements => Some(BattleDialog::Achievements),
            Command::Load => Some(BattleDialog::Load),
            Command::Preferences => Some(BattleDialog::Preferences),
            Command::Help => Some(BattleDialog::Help),
            _ => None,
        }
    }

    pub async fn show(&mut self, dialog: BattleDialog, data: &BoardData, view: Option<&Observation>,
        locale: &mut Locale) -> Result<Option<crate::LoadedGame>, Box<dyn Error>> {
        if dialog == BattleDialog::Help {
            super::show_board_help(data, view, None, locale).await?;
            return Ok(None);
        }
        let root = &data.wesnoth_root;
        let board = Backdrop::capture(FilterMode::Nearest);
        let behind = |w, h| draw_texture_ex(board.texture(), 0., 0., WHITE, DrawTextureParams {
            dest_size: Some(vec2(w,h)), flip_y: true, ..Default::default()
        });
        let art = DialogArt::load(root, Locale::load(root, locale.selected.clone())?)?;
        next_frame().await;
        match dialog {
            BattleDialog::Achievements => achievements::show(root, &art, behind).await?,
            BattleDialog::Load => return super::load_game::choose(root, &art, behind).await,
            BattleDialog::Preferences => {
                let keys = self.bindings.as_mut().map_err(|error| error.to_string())?;
                preferences::show(root, &art, keys, behind).await?;
            }
            BattleDialog::Help => unreachable!(),
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quit_shortcuts_distinguish_the_title_screen_from_the_desktop() {
        use crate::quit::Destination;
        let keys = hotkeys::Bindings::native("[hotkey]\ncommand=quit-to-desktop\nkey=q\nctrl=yes\n[/hotkey]", Default::default());
        let close_game = if cfg!(target_os = "macos") { "Cmd+W" } else { "Ctrl+W" };
        assert_eq!(BattleDialogs::bound_quit(&keys, close_game), Some(Destination::Title));
        assert_eq!(BattleDialogs::bound_quit(&keys, "Ctrl+Q"), Some(Destination::Desktop));
        assert_eq!(BattleDialogs::bound_quit(&keys, "W"), None);
        assert_eq!(BattleDialogs::bound_quit(&keys, "Ctrl+Shift+Q"), None);
    }

    #[test]
    fn battle_shortcuts_follow_bindings_only_for_shared_dialogs() {
        let bindings = hotkeys::Bindings::native(
            "[hotkey]\ncommand=help\nkey=F1\n[/hotkey]\n[hotkey]\ncommand=preferences\nkey=p\nctrl=yes\n[/hotkey]\n[hotkey]\ncommand=changelanguage\nkey=l\n[/hotkey]", Default::default());
        assert_eq!(BattleDialogs::bound_dialog(&bindings, "F1"), Some(BattleDialog::Help));
        assert_eq!(BattleDialogs::bound_dialog(&bindings, "Ctrl+P"), Some(BattleDialog::Preferences));
        assert_eq!(BattleDialogs::bound_dialog(&bindings, "P"), None);
        assert_eq!(BattleDialogs::bound_dialog(&bindings, "L"), None);
    }

    #[test]
    fn battle_load_game_uses_the_configured_load_chord() {
        let bindings = hotkeys::Bindings::native("[hotkey]\ncommand=load\nkey=o\nctrl=yes\n[/hotkey]", Default::default());
        assert_eq!(BattleDialogs::bound_dialog(&bindings, "Ctrl+O"), Some(BattleDialog::Load));
        assert_eq!(BattleDialogs::bound_dialog(&bindings, "O"), None);
    }
}
