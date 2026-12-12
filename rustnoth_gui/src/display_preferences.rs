//! Rustnoth's per-user window mode, shared by every desktop launch path.
use std::{env, fs, io, path::{Path, PathBuf}};
pub(crate) mod speed;

pub(super) fn config_directory() -> io::Result<PathBuf> {
    #[cfg(target_os = "windows")]
    let directory = env::var_os("APPDATA").filter(|p| !p.is_empty()).map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let directory = env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"));
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let directory = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|path| path.is_absolute())
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")));
    directory.map(|path| path.join("Rustnoth"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Cannot locate the user configuration directory"))
}

struct Setting { file: &'static str, off: &'static str, on: &'static str }

const WINDOW: Setting = Setting { file: "window-mode", off: "windowed", on: "fullscreen" };
const GRID: Setting = Setting { file: "map-grid", off: "off", on: "on" };
const SKIP_AI: Setting = Setting { file: "skip-ai-moves", off: "off", on: "on" };
const TURN_DIALOG: Setting = Setting { file: "turn-dialog", off: "off", on: "on" };
const PLANNING_ON_START: Setting = Setting { file: "enable_planning_mode_on_start", off: "off", on: "on" };
const SAVE_REPLAYS: Setting = Setting { file: "save-replays", off: "off", on: "on" };

#[derive(Clone, Copy)]
pub(crate) enum HexReport { Coordinates, Terrain }

impl HexReport {
    fn setting(self) -> Setting {
        let file = match self { Self::Coordinates => "editor-draw-coordinates", Self::Terrain => "editor-draw-terrain-codes" };
        Setting { file, off: "off", on: "on" }
    }
    pub fn load(self) -> io::Result<bool> { self.setting().read(&config_directory()?) }
    pub fn save(self, value: bool) -> io::Result<()> { self.setting().write(&config_directory()?, value) }
}

impl Setting {
    fn read(&self, dir: &Path) -> io::Result<bool> {
        self.read_or(dir, false)
    }

    fn read_or(&self, dir: &Path, default: bool) -> io::Result<bool> {
        match fs::read_to_string(dir.join(self.file)) {
            Ok(value) if value.trim() == self.on => Ok(true),
            Ok(value) if value.trim() == self.off => Ok(false),
            Ok(_) => Err(io::Error::new(io::ErrorKind::InvalidData, format!("Unknown Rustnoth {}", self.file))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(default),
            Err(error) => Err(error),
        }
    }

    fn write(&self, dir: &Path, enabled: bool) -> io::Result<()> {
        fs::create_dir_all(dir)?;
        let pending = dir.join(format!("{}.{}.tmp", self.file, std::process::id()));
        fs::write(&pending, format!("{}\n", if enabled { self.on } else { self.off }))?;
        fs::rename(pending, dir.join(self.file))
    }
}

pub fn load() -> io::Result<bool> { WINDOW.read(&config_directory()?) }
pub fn save(fullscreen: bool) -> io::Result<()> { WINDOW.write(&config_directory()?, fullscreen) }
pub fn grid() -> io::Result<bool> { GRID.read(&config_directory()?) }
pub fn save_grid(enabled: bool) -> io::Result<()> { GRID.write(&config_directory()?, enabled) }
pub fn skip_ai_moves() -> io::Result<bool> { SKIP_AI.read(&config_directory()?) }
pub fn turn_dialog() -> io::Result<bool> { TURN_DIALOG.read(&config_directory()?) }
pub fn planning_on_start() -> io::Result<bool> { PLANNING_ON_START.read(&config_directory()?) }
pub fn set_planning_on_start(on: bool) -> io::Result<()> { PLANNING_ON_START.write(&config_directory()?, on) }
pub fn set_turn_dialog(on: bool) -> io::Result<()> { TURN_DIALOG.write(&config_directory()?, on) }
pub fn save_replays() -> io::Result<bool> { SAVE_REPLAYS.read_or(&config_directory()?, true) }
pub fn set_save_replays(enabled: bool) -> io::Result<()> { SAVE_REPLAYS.write(&config_directory()?, enabled) }
pub fn save_skip_ai_moves(enabled: bool) -> io::Result<()> { SKIP_AI.write(&config_directory()?, enabled) }

const EDITOR_HELP: Setting = Setting { file: "editor-help-text-shown", off: "off", on: "on" };
pub fn editor_help() -> io::Result<bool> { EDITOR_HELP.read_or(&config_directory()?, true) }
pub fn save_editor_help(enabled: bool) -> io::Result<()> { EDITOR_HELP.write(&config_directory()?, enabled) }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MiniLayer { Terrain, Units, Villages, TeamColors, TerrainImages }

impl MiniLayer {
    pub const ALL: [Self;5] = [Self::Terrain, Self::Units, Self::Villages, Self::TeamColors, Self::TerrainImages];

    fn setting(self) -> Setting {
        let file = match self {
            Self::Terrain => "minimap-draw-terrain",
            Self::Units => "minimap-draw-units",
            Self::Villages => "minimap-draw-villages",
            Self::TeamColors => "minimap-unit-coding",
            Self::TerrainImages => "minimap-terrain-coding",
        };
        Setting {file, off:"off", on:"on"}
    }
}

#[derive(Clone, Copy)]
pub(crate) struct MiniLayers([bool; 5]);

impl Default for MiniLayers {
    fn default() -> Self { Self([true; 5]) }
}

impl MiniLayers {
    pub fn load() -> Self {
        let Ok(dir) = config_directory() else { return Self::default() };
        Self(MiniLayer::ALL.map(|layer| layer.setting().read_or(&dir, true).unwrap_or(true)))
    }

    pub fn enabled(self, layer: MiniLayer) -> bool { self.0[layer as usize] }

    pub fn toggle(&mut self, layer: MiniLayer, dir: &Path) -> io::Result<()> {
        let next = !self.enabled(layer);
        layer.setting().write(dir, next)?;
        self.0[layer as usize] = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_modes_are_restored_across_launches() {
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = env::temp_dir().join(format!("rustnoth-display-{}-{unique}", std::process::id()));
        assert!(!WINDOW.read(&dir).unwrap());
        WINDOW.write(&dir, true).unwrap();
        assert!(WINDOW.read(&dir).unwrap());
        WINDOW.write(&dir, false).unwrap();
        assert!(!WINDOW.read(&dir).unwrap());
        assert!(!GRID.read(&dir).unwrap());
        GRID.write(&dir, true).unwrap();
        assert!(GRID.read(&dir).unwrap());
        assert!(!SKIP_AI.read(&dir).unwrap());
        assert!(!PLANNING_ON_START.read(&dir).unwrap());
        PLANNING_ON_START.write(&dir, true).unwrap();
        assert!(PLANNING_ON_START.read(&dir).unwrap());
        fs::remove_file(dir.join(PLANNING_ON_START.file)).unwrap();
        assert!(SAVE_REPLAYS.read_or(&dir, true).unwrap());
        SAVE_REPLAYS.write(&dir, false).unwrap();
        assert!(!SAVE_REPLAYS.read_or(&dir, true).unwrap());
        fs::remove_file(dir.join(SAVE_REPLAYS.file)).unwrap();
        SKIP_AI.write(&dir, true).unwrap();
        assert!(SKIP_AI.read(&dir).unwrap());
        fs::remove_file(dir.join("skip-ai-moves")).unwrap();
        assert!(!WINDOW.read(&dir).unwrap());
        fs::remove_file(dir.join("map-grid")).unwrap();
        assert!(EDITOR_HELP.read_or(&dir, true).unwrap());
        EDITOR_HELP.write(&dir, false).unwrap();
        assert!(!EDITOR_HELP.read_or(&dir, true).unwrap());
        fs::remove_file(dir.join(EDITOR_HELP.file)).unwrap();
        fs::remove_file(dir.join("window-mode")).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
