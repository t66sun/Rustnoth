//! Show or Hide Labels, from gui/window/label_settings.cfg.
use super::*;
use crate::{dialog, title_screen::{self, button_canvas::{self, State}}};
use rustnoth_gui::team_colors::TeamColors;

pub(super) struct PublicSide {
    pub name: Option<Value>,
    pub color: Option<String>,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Category {
    Named(String),
    Side(usize),
    Team,
}

impl Category {
    fn applies(&self, label: &Label) -> bool {
        match self {
            Self::Named(name) => label.config.attribute("category") == Some(name.as_str()),
            Self::Side(side) => label.config.attribute("side").and_then(|s| s.parse().ok()) == Some(*side),
            Self::Team => !label.team().is_empty(),
        }
    }
}

fn side_caption(template: &str, side: usize, name: &str) -> String {
    template.replace("$side_number|", "$side_number").replace("$name|", "$name")
        .replace("$side_number", &side.to_string()).replace("$name", name)
}

#[test]
fn labels_use_the_translated_side_number_without_wml_delimiters() {
    assert_eq!(side_caption("阵营$side_number|（$name）", 2, "精灵"), "阵营2（精灵）");
}

impl Labels {
    pub(super) fn categories(&self, view: &Observation) -> Vec<Category> {
        // Offered category names must come from labels this player can actually see,
        // including ones temporarily suppressed by the player's own display settings.
        let named: BTreeSet<_> = self.entries.keys().filter_map(|at| {
            self.current(*at, view)?.config.attribute("category").filter(|name| !name.is_empty())
        }).collect();
        let mut sides: Vec<_> = self.public_sides.keys().copied().collect();
        // The original dialog sorts its keys as strings (side:10 precedes side:2).
        sides.sort_by_cached_key(usize::to_string);
        named.into_iter().map(|name| Category::Named(name.into()))
            .chain(sides.into_iter().map(Category::Side)).chain([Category::Team]).collect()
    }

    pub(super) fn displayed(&self, at: Hex, view: &Observation) -> Option<&Label> {
        self.current(at, view).filter(|label| !self.hidden.iter().any(|category| category.applies(label)))
    }

    pub(super) fn accept_settings(&mut self, rows: impl IntoIterator<Item = (Category, bool)>) {
        for (category, visible) in rows {
            if visible { self.hidden.remove(&category); } else { self.hidden.insert(category); }
        }
    }

    pub(crate) async fn settings(&mut self, view: &Observation, root: &Path, locale: &mut Locale,
        art: &BoardArt, local_names: &[String]) {
        let categories = self.categories(view);
        let named_colors = self.public_sides.values().any(|s| s.color.is_some())
            .then(|| std::fs::read(root.join("data/core/team-colors.cfg")).ok()).flatten();
        let captions: Vec<_> = categories.iter().map(|category| {
            let mut color = [215; 3];
            let text = match category {
                Category::Named(name) => name.clone(),
                Category::Team => locale.ui("Team Labels").to_owned(),
                Category::Side(side) => {
                    let meta = &self.public_sides[side];
                    let name = meta.name.as_ref().map(|n| locale.value(root, n))
                        .or_else(|| side.checked_sub(1).and_then(|i| local_names.get(i)).filter(|s| !s.is_empty()).cloned())
                        .unwrap_or_else(|| locale.ui("Unknown").to_owned());
                    color = meta.color.as_deref().zip(named_colors.as_deref()).and_then(|(id, bytes)|
                        TeamColors::named_range(bytes, "magenta", id).ok()?.primary_color(1))
                        .unwrap_or_else(|| art.label_category_color(*side));
                    side_caption(locale.ui("Side $side_number ($name)"), *side, &name)
                }
            };
            render::Label::new(&text, false, 17, color, 726., art.font.as_ref(), #[cfg(windows)] art.label_font())
        }).collect();
        let mut checked: Vec<_> = categories.iter().map(|category| !self.hidden.contains(category)).collect();
        if show(root, locale, art, &captions, &mut checked).await {
            self.accept_settings(categories.into_iter().zip(checked));
        }
    }
}

async fn show(root: &Path, locale: &Locale, art: &BoardArt, captions: &[render::Label], checked: &mut [bool]) -> bool {
    let background = dialog::Backdrop::capture(FilterMode::Nearest);
    let load = |path: &str| render::load_texture(&root.join("images").join(path), None);
    let panel_image = load("dialogs/opaque-background.png");
    let highlight = load("dialogs/selection-background.png");
    let checks = ["checkbox", "checkbox-active", "checkbox-pressed", "checkbox-active-pressed"]
        .map(|name| load(&format!("buttons/{name}.png")));
    let buttons = ["", "-active", "-pressed"].map(|suffix| load(&format!("buttons/button_normal/background{suffix}.png")));
    let font = art.font.as_ref();
    let caption = |key, size| render::Label::new(locale.ui(key), false, size, [186, 172, 125], 765., font,
        #[cfg(windows)] art.label_font());
    let title = caption("Show or Hide Labels", 22);
    let actions = [caption("OK", 16), caption("Cancel", 16)];
    let button_w = actions.iter().map(|s| s.size.x + 18.).fold(112., f32::max);
    let width = captions.iter().map(|s| s.size.x + 75.).fold(title.size.x + 30., f32::max)
        .max(2. * button_w + 42.).min(800.);
    let mut tops = vec![0.];
    for label in captions {
        tops.push(tops.last().unwrap() + (label.size.y + 10.).max(31.));
    }
    let content_height = *tops.last().unwrap();
    let bar = title_screen::ListScrollbar::load(root).ok();
    let list_top = (title.size.y + 25.).max(51.);
    let mut scroll = crate::list_scroll::Scroll::default();
    let mut selected: usize = 0;
    let mut focus = 0;
    let mut pressed = None;
    let mut pressed_check = None;
    next_frame().await;
    loop {
        let screen = vec2(screen_width(), screen_height());
        let scale = (screen.x / width).min(screen.y / (list_top + 86.)).clamp(0.01, 1.);
        let canvas = screen / scale;
        let list_height = content_height.min(canvas.y - list_top - 54.);
        let height = list_top + list_height + 54.;
        let origin = ((canvas - vec2(width, height)) / 2.).floor();
        let panel = Rect::new(origin.x, origin.y, width, height);
        set_camera(&dialog::setup_camera(canvas.x, canvas.y));
        draw_texture_ex(background.texture(), 0., 0., WHITE, DrawTextureParams {
            dest_size: Some(canvas), flip_y: true, ..Default::default()
        });
        if let Some(tile) = &panel_image { title_screen::window(panel, tile); }
        else { draw_rectangle(panel.x, panel.y, panel.w, panel.h, DARKGRAY); }
        title.draw(origin + vec2(15., 15.), 0., title.size.y, font);
        let list = Rect::new(origin.x + 15., origin.y + list_top, width - 32., list_height);
        let pointer = Vec2::from(mouse_position()) / scale;
        let mouse_down = is_mouse_button_pressed(MouseButton::Left);
        if is_key_pressed(KeyCode::Tab) {
            let reverse = is_key_down(KeyCode::LeftShift) || is_key_down(KeyCode::RightShift);
            focus = (focus + if reverse { 2 } else { 1 }) % 3;
        }
        if focus == 0 {
            if is_key_pressed(KeyCode::Up) { selected = selected.saturating_sub(1usize); }
            if is_key_pressed(KeyCode::Down) { selected = (selected + 1).min(captions.len() - 1); }
            if is_key_pressed(KeyCode::Up) || is_key_pressed(KeyCode::Down) {
                scroll.reveal(tops[selected], tops[selected + 1] - tops[selected], list_height);
            }
            if is_key_pressed(KeyCode::Space) { checked[selected] = !checked[selected]; }
        }
        let track = Rect::new(list.right() - 15., list.y, 15., list.h);
        let wheel = mouse_wheel().1;
        if let Some(bar) = &bar {
            bar.update(&mut scroll, list, content_height, pointer, wheel, scale);
        } else {
            scroll.update(track, content_height, pointer, mouse_down, is_mouse_button_down(MouseButton::Left),
                if list.contains(pointer) { wheel } else { 0. });
        }
        let body = Rect::new(list.x, list.y, list.w - if content_height > list_height { 15. } else { 0. }, list.h);
        title_screen::clip_list(Some(body), scale);
        if mouse_down { pressed_check = None; }
        for (i, label) in captions.iter().enumerate() {
            let row = Rect::new(body.x, body.y + tops[i] - scroll.offset, body.w, tops[i + 1] - tops[i]);
            if row.bottom() <= body.y || row.y >= body.bottom() { continue; }
            let check = Rect::new(row.right() - 36., row.center().y - 10., 20., 20.);
            let hover = body.contains(pointer) && row.contains(pointer);
            if mouse_down && hover {
                selected = i;
                focus = 0;
                if check.contains(pointer) { pressed_check = Some(i); }
            }
            if is_mouse_button_released(MouseButton::Left) && pressed_check == Some(i) && hover && check.contains(pointer) {
                checked[i] = !checked[i];
            }
            draw_rectangle(row.x, row.y, row.w, row.h, Color::from_rgba(0, 0, 0, 89));
            if (selected == i || hover) && let Some(tex) = &highlight {
                title_screen::highlight_row(row, selected == i, tex);
            }
            label.draw(vec2(row.x + 5., (row.center().y - label.size.y / 2.).floor()), 0., label.size.y, font);
            if let Some(tex) = &checks[2 * usize::from(checked[i]) + usize::from(check.contains(pointer))] {
                draw_texture(tex, check.x, (check.center().y - tex.height()/2.).floor(), WHITE);
            }
        }
        title_screen::clip_list(None, scale);
        let ok = Rect::new(list.right() - 2. * button_w - 10., list.bottom() + 10., button_w, 26.);
        let cancel = Rect::new(ok.right() + 10., ok.y, button_w, 26.);
        let hovered = [ok, cancel].iter().position(|r| r.contains(pointer));
        if mouse_down { pressed = hovered; }
        for (i, (r, label)) in [ok, cancel].into_iter().zip(&actions).enumerate() {
            let state = if hovered == Some(i) && pressed == Some(i) { State::Pressed }
                else if hovered == Some(i) || focus == i + 1 { State::Focused } else { State::Enabled };
            if let Some(tex) = &buttons[state as usize] { button_canvas::draw(r, tex, state); }
            label.draw((r.center() - label.size/2.).floor(), 0., label.size.y, font);
        }
        let clicked = if is_mouse_button_released(MouseButton::Left) { pressed.take().filter(|p| Some(*p) == hovered) } else { None };
        let confirm = is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter) || focus != 0 && is_key_pressed(KeyCode::Space);
        set_default_camera();
        if is_key_pressed(KeyCode::Escape) || clicked == Some(1) || confirm && focus == 2 { return false; }
        if clicked == Some(0) || confirm { return true; }
        next_frame().await;
    }
}
