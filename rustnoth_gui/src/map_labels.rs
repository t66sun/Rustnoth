//! Persistent battlefield labels. Team labels take precedence over global labels at the same hex.
mod settings;
mod replay;
use crate::map_menus::Command;
use crate::{render::{self, BoardArt}, title_screen::locale::Locale};
use engine_lite::{hex::Hex, observation::{Observation, ObservedTile}, wml::{Node, Value}};
use macroquad::prelude::*;
use rustnoth_gui::{layout::BoardLayout, save_replay::set};
use std::{collections::{BTreeMap, BTreeSet}, path::Path};

pub(crate) fn shortcut(commands: &[Command]) -> Option<(Command, bool)> {
    use KeyCode::*;
    let ctrl = is_key_down(LeftControl) || is_key_down(RightControl);
    let cmd = is_key_down(LeftSuper) || is_key_down(RightSuper);
    let alt = is_key_down(LeftAlt) || is_key_down(RightAlt);
    let system = if cfg!(target_os = "macos") { cmd && !ctrl } else { ctrl && !cmd };
    if is_key_down(LeftShift) || is_key_down(RightShift) { return None; }
    if system && !alt && is_key_pressed(C) && commands.contains(&Command::ClearLabels) {
        return Some((Command::ClearLabels, false));
    }
    if is_key_pressed(L) && (alt && !ctrl && !cmd || system && !alt) {
        return commands.iter().find(|c| matches!(c, Command::SetLabel(_))).map(|c| (*c, system));
    }
    None
}

struct Label {
    config: Node,
    at: Hex,
    text: String,
    immutable: bool,
    in_fog: bool,
    in_shroud: bool,
    color: Color,
    painted: std::cell::RefCell<Option<(u16, render::Label)>>,
}

const LABEL_BLUE: Color = Color::from_rgba(107, 140, 255, 255);

impl Label {
    fn read(config: &Node) -> Option<Self> {
        let at = Hex::from_wml(config.attribute("x")?.parse().ok()?, config.attribute("y")?.parse().ok()?)?;
        let flag = |key, fallback| config.attribute(key).map_or(fallback, |s| matches!(s, "yes" | "true" | "on" | "1"));
        let color = config.attribute("color").and_then(|s| {
            let mut rgb = s.split(',').map(|n| n.trim().parse::<u8>().ok());
            Some(Color::from_rgba(rgb.next()??, rgb.next()??, rgb.next()??, 255))
        }).unwrap_or(LABEL_BLUE);
        Some(Self { config: config.clone(), at, text: config.attribute("text").unwrap_or("").into(),
            immutable: flag("immutable", true), in_fog: flag("visible_in_fog", true),
            in_shroud: flag("visible_in_shroud", false), color, painted: Default::default() })
    }

    fn team(&self) -> &str { self.config.attribute("team_name").unwrap_or("") }

    fn shown(&self, view: &Observation) -> bool {
        let current = tile(view, self.at);
        let south = Hex { x: self.at.x, y: self.at.y.saturating_add(1) };
        let shrouded = current.is_none() || south.y < view.height && tile(view, south).is_none();
        (self.in_shroud || !shrouded) && (self.in_fog || current.is_some_and(|t| t.visible))
    }
}

fn tile(view: &Observation, at: Hex) -> Option<&ObservedTile> {
    view.tiles.binary_search_by_key(&(at.y, at.x), |t| (t.position.y, t.position.x))
        .ok().map(|i| &view.tiles[i])
}

#[derive(Default)]
pub(super) struct Labels {
    teams: BTreeMap<usize, String>,
    public_sides: BTreeMap<usize, settings::PublicSide>,
    hidden: BTreeSet<settings::Category>,
    entries: BTreeMap<Hex, BTreeMap<String, Label>>,
    modified: bool,
    opening: Node,
    timeline: Vec<replay::TimedEdit>,
    replay_skip: usize,
}

impl Labels {
    pub fn new(scenario: &Node) -> Self {
        let mut labels = Self::default();
        for (i, (_, side)) in scenario.children.iter().filter(|(tag, _)| tag == "side").enumerate() {
            let number = side.attribute("side").and_then(|s| s.parse().ok()).unwrap_or(i + 1);
            let team = side.attribute("team_name").filter(|s| !s.is_empty()).map(str::to_owned)
                .unwrap_or_else(|| number.to_string());
            labels.teams.insert(number, team);
            if !matches!(side.attribute("hidden"), Some("yes" | "true" | "on" | "1")) {
                let name = ["side_name", "user_team_name"].iter().find_map(|key| {
                    side.attributes.get(*key).filter(|v| !v.text.is_empty()).cloned()
                });
                labels.public_sides.insert(number, settings::PublicSide {
                    name, color: side.attribute("color").filter(|s| !s.is_empty()).map(str::to_owned),
                });
            }
        }
        labels.read_entries(scenario);
        labels.opening = labels.entries_config();
        labels
    }

    fn read_entries(&mut self, config: &Node) {
        self.entries.clear();
        for (_, cfg) in config.children.iter().filter(|(tag, _)| tag == "label") {
            if let Some(label) = Label::read(cfg) {
                self.entries.entry(label.at).or_default().insert(label.team().into(), label);
            }
        }
    }

    pub fn localize(&mut self, root: &Path, locale: &mut Locale) {
        for label in self.entries.values_mut().flat_map(|rows| rows.values_mut()) {
            label.text = locale.attribute(root, &label.config, "text", "");
        }
    }

    fn entries_config(&self) -> Node {
        Node {
            children: self.entries.values().flat_map(|labels| labels.values())
                .map(|label| ("label".into(), label.config.clone())).collect(),
            ..Default::default()
        }
    }

    fn team(&self, side: usize) -> &str {
        self.teams.get(&side).map_or("", String::as_str)
    }

    fn current(&self, at: Hex, view: &Observation) -> Option<&Label> {
        let group = self.entries.get(&at)?;
        group.get(self.team(view.side)).or_else(|| group.get("")).filter(|label| label.shown(view))
    }

    pub fn editable(&self, at: Hex, view: &Observation) -> bool {
        tile(view, at).is_some() && self.current(at, view).is_none_or(|label| !label.immutable)
    }

    pub fn text(&self, at: Hex, view: &Observation) -> &str {
        self.current(at, view).map_or("", |label| &label.text)
    }

    pub fn place(&mut self, at: Hex, view: &Observation, team_only: bool, text: String, side_color: Color, step: usize) {
        if !self.editable(at, view) { return; }
        let team = if team_only { self.team(view.side).to_owned() } else { String::new() };
        let group = self.entries.entry(at).or_default();
        if group.get(&team).is_some_and(|label| label.immutable) { return; }
        if text.is_empty() {
            let removed = group.remove(&team);
            if group.is_empty() { self.entries.remove(&at); }
            if let Some(mut old) = removed {
                set(&mut old.config, "text", "");
                self.record(step, replay::Edit::Place(old.config));
            }
            return;
        }
        let color = if team_only { LABEL_BLUE } else { side_color };
        let [r, g, b, _]: [u8; 4] = color.into();
        let (x, y) = at.to_wml().expect("observed map coordinate");
        let mut cfg = Node::default();
        set(&mut cfg, "x", x);
        set(&mut cfg, "y", y);
        set(&mut cfg, "text", &text);
        set(&mut cfg, "side", view.side);
        set(&mut cfg, "color", format!("{r},{g},{b}"));
        set(&mut cfg, "team_name", &team);
        set(&mut cfg, "immutable", "no");
        group.insert(team, Label { at, text, config: cfg.clone(), immutable: false, in_fog: true,
            in_shroud: false, color, painted: Default::default() });
        self.record(step, replay::Edit::Place(cfg));
    }

    pub fn clear(&mut self, side: usize, step: usize) {
        self.clear_entries(side);
        self.record(step, replay::Edit::Clear(side));
    }

    fn clear_entries(&mut self, side: usize) {
        let team = self.team(side).to_owned();
        self.entries.retain(|_, group| {
            group.retain(|key, label| label.immutable || !key.is_empty() && *key != team);
            !group.is_empty()
        });
    }

    pub fn draw(&self, art: &BoardArt, view: &Observation, layout: &BoardLayout) {
        let viewport = render::board_viewport();
        let zoom = (layout.tile_size() / 72.).max(1.);
        let size = (14. * zoom).round() as u16;
        for at in self.entries.keys() {
            let Some(label) = self.displayed(*at, view) else { continue };
            let [x, y] = layout.tile_origin(*at);
            let center = x + layout.tile_size() / 2.;
            let top = y + layout.tile_size() - f32::from(size);
            if !viewport.contains([center, top]) || label.text.is_empty() { continue; }
            let mut cached = label.painted.borrow_mut();
            if cached.as_ref().is_none_or(|(s, _)| *s != size) {
                let [r, g, b, _]: [u8; 4] = label.color.into();
                *cached = Some((size, render::Label::new(&label.text, label.color == LABEL_BLUE,
                    size, [r, g, b], 13. * f32::from(size), art.font.as_ref(), #[cfg(windows)] art.label_font())));
            }
            let paint = &cached.as_ref().unwrap().1;
            let left = (center - paint.size.x / 2.).floor();
            // Clip edge labels to the map, including at zooms where one line exceeds a hex.
            unsafe { get_internal_gl().quad_gl.scissor(Some((viewport.x as i32, viewport.y as i32,
                viewport.width as i32, viewport.height as i32))); }
            paint.draw(vec2(left, top.floor()), 0., f32::from(size) * 4., art.font.as_ref());
            unsafe { get_internal_gl().quad_gl.scissor(None); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_lite::wml;

    fn view(side: usize) -> Observation {
        let tiles = (0..2).flat_map(|y| (0..3).map(move |x| ObservedTile {
            position: Hex { x, y }, visible: true, terrain: "Gg".into(),
            village_owner: None, time_color: [0; 3],
        })).collect();
        Observation { side, tiles, allied_sides: vec![side], gold: None,
            width: 3, height: 2, units: Vec::new() }
    }

    #[test]
    fn team_override_clear_and_authored_lock_survive_the_label_checkpoint() {
        let cfg = wml::parse(b"[side]\nteam_name=loyalists\n[/side]\n[side]\nteam_name=rebels\n[/side]\n[label]\nx=1\ny=1\ntext=Citadel\n[/label]").unwrap();
        let mut labels = Labels::new(&cfg);
        let a = view(1);
        let b = view(2);
        let locked = Hex { x: 0, y: 0 };
        let at = Hex { x: 2, y: 0 };
        assert!(!labels.editable(locked, &a));
        labels.place(locked, &a, false, "overwrite".into(), RED, 0);
        labels.place(at, &a, false, "bridge".into(), RED, 0);
        labels.place(at, &a, true, "hold".into(), RED, 0);
        labels.place(at, &b, true, "attack".into(), BLUE, 0);
        assert_eq!(labels.text(at, &a), "hold");
        assert_eq!(labels.text(at, &b), "attack");
        labels.place(at, &a, true, String::new(), RED, 0);
        assert_eq!(labels.text(at, &a), "bridge");
        labels.clear(1, 0);

        let mut output = Vec::new();
        engine_lite::wml_emit::write_translatable_config(&mut output, &labels.checkpoint().unwrap()).unwrap();
        let mut resumed = Labels::new(&cfg);
        resumed.restore(&wml::parse(output).unwrap(), 0).unwrap();
        assert_eq!(resumed.text(locked, &a), "Citadel");
        assert_eq!(resumed.text(at, &a), "");
        assert_eq!(resumed.text(at, &b), "attack");
    }

    #[test]
    fn label_settings_apply_to_visible_public_labels_team_labels_and_authored_categories() {
        use settings::Category::*;
        let cfg = wml::parse("[side]\nteam_name=A\n[/side]\n[side]\nteam_name=B\nhidden=yes\n[/side]\n\
            [label]\nx=1\ny=1\ntext=Castle\ncategory=Places\n[/label]\n\
            [label]\nx=2\ny=1\ntext=Enemy signal\ncategory=Secret\nteam_name=B\n[/label]\n\
            [label]\nx=3\ny=1\ntext=Ambush\ncategory=Ambushes\nvisible_in_fog=no\n[/label]").unwrap();
        let mut labels = Labels::new(&cfg);
        let mut player = view(1);
        player.tiles[2].visible = false;
        let castle = Hex { x: 0, y: 0 };
        let team = Hex { x: 0, y: 1 };
        let public = Hex { x: 1, y: 1 };
        labels.place(team, &player, true, "Meet here".into(), RED, 0);
        labels.place(public, &player, false, "Bridge".into(), RED, 0);

        let places = Named("Places".into());
        let rows = vec![places.clone(), Side(1), Team];
        assert_eq!(labels.categories(&player), rows);
        assert!(labels.hidden.is_empty());
        assert!(labels.displayed(castle, &player).is_some());
        labels.accept_settings([(places.clone(), false), (Team, false)]);
        assert!(labels.displayed(castle, &player).is_none());
        assert!(!labels.editable(castle, &player));
        assert!(labels.displayed(team, &player).is_none());
        assert_eq!(labels.displayed(public, &player).unwrap().text, "Bridge");
        assert_eq!(labels.categories(&player), rows);
        labels.accept_settings([(places, true), (Team, true), (Side(1), false)]);
        assert_eq!(labels.displayed(castle, &player).unwrap().text, "Castle");
        assert!(labels.displayed(team, &player).is_none());
        assert!(labels.displayed(public, &player).is_none());
        labels.accept_settings([(Side(1), true)]);
        assert_eq!(labels.displayed(team, &player).unwrap().text, "Meet here");
        assert!(labels.displayed(team, &view(2)).is_none());
        assert!(labels.displayed(Hex { x: 1, y: 0 }, &player).is_none());
        assert!(labels.displayed(Hex { x: 2, y: 0 }, &player).is_none());
    }

    #[test]
    fn place_label_respects_shroud_and_never_prefills_fog_hidden_text() {
        let cfg = wml::parse(b"[label]\nx=1\ny=1\ntext=Secret\nvisible_in_fog=no\n[/label]").unwrap();
        let labels = Labels::new(&cfg);
        let mut player = view(1);
        let at = Hex { x: 0, y: 0 };
        assert_eq!(labels.text(at, &player), "Secret");
        player.tiles[0].visible = false;
        assert_eq!(labels.text(at, &player), "");
        player.tiles[0].visible = true;
        player.tiles.remove(3);
        assert_eq!(labels.text(at, &player), "");
        player.tiles.remove(0);
        assert!(!labels.editable(at, &player));
    }

    #[test]
    fn replay_steps_show_each_edit_to_the_viewing_team_and_keep_the_old_slot_snapshot() {
        let original = wml::parse("[side]\nteam_name=A\n[/side]\n[side]\nteam_name=B\n[/side]\n[label]\nx=1\ny=1\ntext=Keep\n[/label]").unwrap();
        let mut labels = Labels::new(&original);
        let at = Hex { x: 2, y: 0 };
        let a = view(1);
        let b = view(2);
        labels.place(at, &a, false, "Rally".into(), RED, 1);
        labels.place(at, &a, true, "Secret".into(), RED, 1);
        labels.place(at, &a, true, "North".into(), RED, 2);
        labels.place(at, &a, true, String::new(), RED, 2);
        labels.clear(a.side, 3);

        let mut serialized = Vec::new();
        engine_lite::wml_emit::write_translatable_config(&mut serialized, &labels.checkpoint().unwrap()).unwrap();
        let mut reopened = Labels::new(&original);
        reopened.restore(&wml::parse(serialized).unwrap(), 3).unwrap();
        let mut changes = reopened.begin_playback();
        assert!(!reopened.play_due_edit(&mut changes, 0));
        assert_eq!(reopened.text(at, &a), "");
        assert!(reopened.play_due_edit(&mut changes, 1));
        assert_eq!(reopened.text(at, &b), "Rally");
        assert!(reopened.play_due_edit(&mut changes, 1));
        assert_eq!(reopened.text(at, &a), "Secret");
        assert_eq!(reopened.text(at, &b), "Rally");
        assert!(!reopened.play_due_edit(&mut changes, 1));
        assert!(reopened.play_due_edit(&mut changes, 2));
        assert_eq!(reopened.text(at, &a), "North");
        assert!(reopened.play_due_edit(&mut changes, 2));
        assert_eq!(reopened.text(at, &a), "Rally");
        assert!(reopened.play_due_edit(&mut changes, 3));
        assert_eq!(reopened.text(at, &a), "");
        assert_eq!(reopened.text(Hex { x: 0, y: 0 }, &a), "Keep");
        assert!(changes.is_empty());

        let legacy = wml::parse("[label]\nx=3\ny=1\ntext=Old save\nimmutable=no\n[/label]").unwrap();
        reopened.restore(&legacy, 7).unwrap();
        assert_eq!(reopened.text(at, &b), "Old save");
        let mut old_changes = reopened.begin_playback();
        assert!(!reopened.play_due_edit(&mut old_changes, 6));
        assert_eq!(reopened.text(at, &b), "");
        assert!(reopened.play_due_edit(&mut old_changes, 7));
        assert_eq!(reopened.text(at, &b), "Old save");
    }

    #[test]
    fn map_labels_reopen_from_a_saved_game_slot() {
        use crate::{BoardData, saved_game};
        use rustnoth_gui::session::Players;
        use std::{fs, time::{SystemTime, UNIX_EPOCH}};
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let temp = std::env::temp_dir().join(format!("rustnoth-map-label-{stamp}"));
        fs::create_dir_all(temp.join("data/core/images")).unwrap();
        let source = b"[scenario]\nid=labels\n[side]\nteam_name=loyalists\n[/side]\n[/scenario]";
        let mut board = BoardData::from_source(source, b"[units]\n[/units]", temp.clone(), temp.clone(), 17).unwrap();
        let player = view(1);
        let at = Hex { x: 1, y: 1 };
        board.labels.place(at, &player, true, "北岸".into(), RED, 0);
        saved_game::save(&temp, "Label", &board, Players::HotSeat, None, &[], None, None, None).unwrap();
        drop(board);
        let (loaded, _) = saved_game::load(&saved_game::slots(&temp).unwrap()[0], &temp).unwrap();
        assert_eq!(loaded.labels.text(at, &player), "北岸");
        assert_eq!(loaded.labels.text(at, &view(2)), "");
        fs::remove_dir_all(&temp).unwrap();
    }
}
