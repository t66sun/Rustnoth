//! The GUI2 drop_down_list.cfg grid links the icon, name and shortcut columns across rows.
use super::{Command, Group};
use crate::title_screen::{self, locale::Locale};
use macroquad::prelude::*;
use std::{collections::HashMap, fs, path::{Path, PathBuf}};

#[derive(Default)]
struct Metrics {
    icon: f32,
    name: f32,
    shortcut: f32,
    text_height: f32,
}

#[derive(Clone, Copy)]
pub(super) struct Layout {
    frame: Rect,
    row_height: f32,
    scale: f32,
    icon_width: f32,
    pub visible: usize,
}

impl Layout {
    fn new(cols: Metrics, count: usize, anchor: Vec2, canvas: Vec2, s: f32) -> Self {
        let width = ((53. + cols.icon + cols.name + cols.shortcut) * s).min(canvas.x);
        let row_height = (14. + cols.text_height).max(10. + cols.icon).max(26.) * s;
        let below = canvas.y - anchor.y - s;
        let available = below.max(anchor.y).min(700. * s);
        let visible = count.min(((available - 2. * s) / row_height).floor().max(1.) as usize);
        let height = visible as f32 * row_height + 2. * s;
        let x = anchor.x.min(canvas.x - width).max(0.);
        let y = if below >= height { anchor.y + s } else { (anchor.y - height).max(0.) };
        Self { frame: Rect::new(x, y, width, height), row_height, scale: s, visible, icon_width: cols.icon * s }
    }

    fn row(&self, i: usize) -> Rect {
        Rect::new(self.frame.x + self.scale, self.frame.y + self.scale + self.row_height * i as f32,
            self.frame.w - 2. * self.scale, self.row_height)
    }

    pub fn row_at(&self, pointer: Vec2) -> Option<usize> {
        (0..self.visible).find(|&i| self.row(i).contains(pointer))
    }

    pub fn submenu_anchor(&self, row: usize) -> Vec2 {
        self.row(row).point() - Vec2::splat(self.scale)
    }
}

struct Caption {
    text: String,
    size: Vec2,
    pixels: Option<Texture2D>,
    font_size: u16,
    color: [u8; 3],
}

struct Fonts {
    #[cfg(windows)]
    pango: Option<crate::title_screen::tip_pango::Text>,
}

impl Fonts {
    fn caption(&self, text: &str, size: u16, color: [u8; 3], fallback: Option<&Font>) -> Caption {
        #[cfg(windows)]
        let pixels = self.pango.as_ref().filter(|_| !text.is_empty()).map(|pango| {
            let texture = Texture2D::from_image(&pango.button(text, size, color));
            texture.set_filter(FilterMode::Nearest);
            texture
        });
        #[cfg(not(windows))]
        let pixels: Option<Texture2D> = None;
        let dims = pixels.as_ref().map_or_else(|| {
            let m = measure_text(text, fallback, size, 1.);
            vec2(m.width.ceil(), f32::from(size) + 4.)
        }, |tex| tex.size());
        Caption { text: text.to_owned(), size: dims, pixels, font_size: size, color }
    }
}

impl Caption {
    fn draw(&self, x: f32, center_y: f32, scale: f32, fallback: Option<&Font>) {
        if self.text.is_empty() { return; }
        let x = x.floor();
        if let Some(tex) = &self.pixels {
            draw_texture_ex(tex, x, (center_y - self.size.y * scale / 2.).floor(), WHITE,
                DrawTextureParams { dest_size: Some(self.size * scale), ..Default::default() });
        } else {
            let m = measure_text(&self.text, fallback, self.font_size, scale);
            let [r, g, b] = self.color;
            draw_text_ex(&self.text, x, (center_y + m.offset_y - m.height / 2.).round(), TextParams {
                font: fallback, font_size: self.font_size, font_scale: scale,
                color: Color::from_rgba(r, g, b, 255), ..Default::default()
            });
        }
    }
}

struct Entry {
    icon: Option<Texture2D>,
    name: Caption,
    shortcut: Caption,
}

pub(in crate) struct Art {
    root: PathBuf,
    fonts: Fonts,
    button_text: [Caption; 2],
    buttons: [[Option<Texture2D>; 3]; 2],
    background: Option<Texture2D>,
    focus: Option<Texture2D>,
    default_zoom_icon: Option<Texture2D>,
    checkbox: [Option<Texture2D>; 2],
    bindings: HashMap<String, String>,
    entries: HashMap<&'static str, Entry>,
    scenario_entries: HashMap<usize, (engine_lite::wml::Value, String, Entry)>,
    turn_entries: HashMap<(crate::turn_history::Mode, i32), Entry>,
}

fn bindings(source: &str) -> HashMap<String, String> {
    let mut result = HashMap::<String, Vec<String>>::new();
    title_screen::native_bindings(source, |id, key| {
        let keys = result.entry(id.to_owned()).or_default();
        let key = key.to_lowercase();
        if !keys.contains(&key) { keys.push(key); }
    });
    result.entry("quit".into()).or_default().push("escape".into());
    result.into_iter().map(|(id, keys)| (id, keys.join(", "))).collect()
}

impl Art {
    pub(crate) fn new(root: &Path, locale: &Locale, fallback: Option<&Font>) -> Self {
        let fonts = Fonts {
            #[cfg(windows)]
            pango: crate::title_screen::tip_pango::Text::load(root, locale.game("Lato")),
        };
        let button_text = ["Menu", "Actions"].map(|name|
            fonts.caption(locale.game(name), 14, [186, 172, 125], fallback));
        let images = root.join("images");
        let buttons = ["menu_button_copper_H20", "menu_button_small_copper_H20"].map(|base| {
            ["", "-active", "-pressed"].map(|suffix| {
                crate::render::load_texture(&images.join(format!("buttons/button_menu/{base}{suffix}.png")), None)
            })
        });
        let texture = |name: &str| crate::render::load_texture(&images.join("dialogs").join(name), None);
        let background = texture("menu-background.png");
        let focus = texture("selection-background.png");
        let default_zoom_icon = crate::render::load_texture(&images.join("icons/action/zoomdefault_25-pressed.png"), None);
        let checkbox = ["checkbox.png", "checkbox-pressed.png"]
            .map(|name| crate::render::load_greyscale(&images.join("buttons").join(name)));
        Self { root: images, fonts, button_text, buttons, background, default_zoom_icon, checkbox,
            focus, entries: HashMap::new(), scenario_entries: HashMap::new(), turn_entries: HashMap::new(),
            bindings: bindings(&fs::read_to_string(root.join("data/core/hotkeys.cfg")).unwrap_or_default()) }
    }

    pub(crate) fn update_shortcuts(&mut self, keys: impl Iterator<Item = (&'static str, String)>) {
        for (id, shortcut) in keys {
            self.bindings.insert(id.to_owned(), shortcut.to_lowercase());
            self.entries.remove(id);
        }
    }

    pub(crate) fn prepare(&mut self, commands: &[Command], locale: &Locale, fallback: Option<&Font>) {
        for command in commands.iter().chain(&Command::ZOOM) {
            if matches!(command, Command::Scenario(_, _)) { continue; }
            let (id, msgid) = command.metadata();
            if let Command::GoTurn(mode, round) = *command {
                self.turn_entries.entry((mode, round)).or_insert_with(|| Entry {
                    icon: None,
                    name: self.fonts.caption(&locale.game(msgid).replace("$number", &round.to_string()), 15, [215;3], fallback),
                    shortcut: self.fonts.caption("", 15, [215;3], fallback),
                });
                continue;
            }
            let submenu = matches!(command, Command::Turns(_));
            self.entries.entry(id).or_insert_with(|| Entry {
                icon: if matches!(command, Command::Planning(_) | Command::DelayShroud(_)) { None } else { crate::render::load_texture(&self.root.join(if submenu { "icons/arrows/short_arrow_right_25.png".to_owned() }
                    else { format!("icons/action/{id}_25.png") }), None) },
                name: self.fonts.caption(if submenu { locale.game(msgid) } else { locale.ui(msgid).trim_start_matches("whiteboard^") }, 15, [215; 3], fallback),
                shortcut: self.fonts.caption(self.bindings.get(id).map_or("", String::as_str), 15, [215; 3], fallback),
            });
        }
    }

    pub(crate) fn prepare_scenario(&mut self, index: usize, label: &engine_lite::wml::Value, image: &str,
        assets: &rustnoth_gui::assets::AssetCatalog, root: &Path, locale: &mut Locale, fallback: Option<&Font>) {
        if self.scenario_entries.get(&index).is_some_and(|(old, icon, _)| old == label && icon == image) { return; }
        let name = locale.value(root, label);
        let icon = crate::render::combat_motion::sprite(assets,
            if image.is_empty() { "buttons/WML-custom.png" } else { image }, None);
        let entry = Entry { icon, name: self.fonts.caption(&name, 15, [215; 3], fallback),
            shortcut: self.fonts.caption("", 15, [215; 3], fallback) };
        self.scenario_entries.insert(index, (label.clone(), image.into(), entry));
    }

    fn entry(&self, command: Command) -> &Entry {
        match command {
            Command::Scenario(index, _) => &self.scenario_entries[&index].2,
            Command::GoTurn(mode, round) => &self.turn_entries[&(mode, round)],
            _ => &self.entries[command.metadata().0],
        }
    }

    pub(super) fn layout(&self, commands: &[Command], anchor: Vec2, canvas: Vec2, scale: f32) -> Layout {
        let mut cols = Metrics::default();
        for cmd in commands {
            let item = self.entry(*cmd);
            if matches!(cmd, Command::Planning(_) | Command::DelayShroud(_)) { cols.icon = 20.; }
            else if item.icon.is_some() { cols.icon = cols.icon.max(18.); }
            cols.name = cols.name.max(item.name.size.x);
            cols.shortcut = cols.shortcut.max(item.shortcut.size.x);
            cols.text_height = cols.text_height.max(item.name.size.y).max(item.shortcut.size.y);
        }
        Layout::new(cols, commands.len(), anchor, canvas, scale)
    }

    pub(super) fn draw_buttons(&self, bounds: [Rect; 2], compact: bool, s: f32, pointer: Vec2,
                               pressed: Option<Group>, font: Option<&Font>) {
        for (i, group) in [Group::Menu, Group::Actions].into_iter().enumerate() {
            let r = bounds[i];
            let active = r.contains(pointer);
            let down = active && pressed == Some(group);
            let state = if down { 2 } else { usize::from(active) };
            if let Some(tex) = &self.buttons[usize::from(compact)][state] {
                blit(tex, r);
            }
            let label = &self.button_text[i];
            let shift = if down { s } else { 0. };
            label.draw(r.center().x - label.size.x * s / 2. + shift, r.center().y + shift, s, font);
        }
    }

    pub(super) fn draw_popup(&self, commands: &[Command], layout: Layout, focus: Option<usize>,
                             keyboard_focus: bool, first: usize, default_zoom: bool, font: Option<&Font>) {
        let r = layout.frame;
        let s = layout.scale;
        fill(r, Color::from_rgba(114,79,46,255));
        let inside = Rect::new(r.x+s, r.y+s, r.w-2.*s, r.h-2.*s);
        if let Some(bg) = &self.background { title_screen::tiled(inside, bg); }
        else { fill(inside, Color::from_rgba(17,20,29,255)); }
        for (i, cmd) in commands.iter().skip(first).take(layout.visible).enumerate() {
            let r = layout.row(i);
            if focus == Some(first + i) && let Some(tex) = &self.focus {
                if keyboard_focus {
                    fill(r, Color::from_rgba(185, 158, 75, 255));
                    blit(tex, Rect::new(r.x+s, r.y+s, r.w-2.*s, r.h-2.*s));
                } else {
                    blit(tex, r);
                }
            } else {
                fill(r, Color::from_rgba(0,0,0,89));
            }
            let item = self.entry(*cmd);
            let icon = if *cmd == Command::ZoomDefault && default_zoom { self.default_zoom_icon.as_ref() } else { None };
            if let Command::Planning(checked) | Command::DelayShroud(checked) = cmd {
                if let Some(tex) = &self.checkbox[usize::from(*checked)] {
                    blit(tex, Rect::new(r.x+5.*s, (r.center().y-9.*s).floor(), tex.width()*s, tex.height()*s));
                }
            } else if let Some(icon) = icon.or(item.icon.as_ref()) {
                draw_texture_ex(icon, r.x+5.*s, (r.center().y-9.*s).floor(), WHITE, DrawTextureParams {
                    source: (!matches!(cmd, Command::Scenario(_, _))).then_some(Rect::new(3.,3.,18.,18.)),
                    dest_size: Some(vec2(18.*s,18.*s)), ..Default::default()
                });
            }
            item.name.draw(r.x + 12.*s + layout.icon_width, r.center().y, s, font);
            item.shortcut.draw(r.right() - (12.+item.shortcut.size.x)*s, r.center().y, s, font);
        }
    }
}

fn blit(tex: &Texture2D, r: Rect) {
    draw_texture_ex(tex, r.x, r.y, WHITE, DrawTextureParams { dest_size: Some(r.size()), ..Default::default() });
}

fn fill(r: Rect, color: Color) {
    draw_rectangle(r.x, r.y, r.w, r.h, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linked_columns_align_shortcuts_and_flip_above_a_bottom_edge_click() {
        let cols = Metrics { name: 120., shortcut: 96., icon: 18., text_height: 19. };
        let popup = Layout::new(cols, 3, vec2(1160., 795.), vec2(1200., 820.), 1.);
        assert_eq!(popup.frame, Rect::new(913.,694.,287.,101.));
        assert_eq!(popup.row(1), Rect::new(914.,728.,285.,33.));
        assert_eq!(popup.row_at(vec2(1000.,740.)), Some(1));
        assert_eq!(popup.row_at(vec2(1160.,795.)), None);
        let toolbar = Layout::new(Metrics { text_height: 19., ..Default::default() }, 2,
            vec2(1.,24.), vec2(1200.,820.),1.);
        assert_eq!(toolbar.frame, Rect::new(1.,25.,53.,68.));
    }

    #[test]
    fn shortcuts_follow_installed_bindings_and_wesnoths_quit_key() {
        let values = bindings("[hotkey]\ncommand=quit\nkey=w\n{IF_APPLE_CMD_ELSE_CTRL}\n[/hotkey]\n[hotkey]\ncommand=zoomin\nkey=\"=\"\n[/hotkey]\n[hotkey]\ncommand=zoomin\nkey=\"+\"\n[/hotkey]");
        assert_eq!(values["zoomin"], "=, +");
        assert_eq!(values["quit"], if cfg!(target_os="macos") { "cmd+w, escape" } else { "ctrl+w, escape" });
    }
}
