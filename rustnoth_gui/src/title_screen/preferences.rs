//! Wesnoth's Preferences window, with the General and Display pages.
use super::{DialogArt, dialog, languages::Label, load_texture, version};
mod hotkey_list;
use crate::display_preferences::{self, speed::{FACTORS, Speed}};
use macroquad::prelude::*;
use std::{error::Error, io, path::Path};

const GOLD: Color = Color::from_rgba(186, 172, 125, 255);
const LABEL: Color = Color::from_rgba(215, 215, 215, 255);
const BORDER: Color = Color::from_rgba(114, 79, 46, 255);
const TABS: [(&str, &str); 6] = [
    ("General", "icons/icon-general"), ("Hotkeys", "icons/icon-hotkeys"),
    ("Display", "icons/icon-display"), ("Sound", "icons/icon-music"),
    ("Multiplayer", "icons/icon-multiplayer"), ("Advanced", "icons/icon-advanced"),
];

// Keep each localized Pango layout for the lifetime of the window. The number
// beside the factor slider is a separate label, spaced by five pixels in GUI2.
struct Captions {
    title: Label,
    tabs: [Label; 6],
    scroll: Label,
    factor: Label,
    values: [Label; FACTORS.len()],
    skip_ai: Label,
    turn_dialog: Label,
    planning_on_start: Label,
    accelerated: Label,
    save_replays: Label,
    fullscreen: Label,
    grid: Label,
    close: Label,
}

impl Captions {
    fn new(art: &DialogArt) -> Self {
        let gold = [186, 172, 125];
        let text = [215; 3];
        let font = art.font.as_ref();
        let label = |msg, point, rgb| Label::new(art, font, art.locale.ui(msg), point, rgb);
        Self {
            title: label("Preferences", 22, gold),
            tabs: TABS.map(|(name, _)| label(name, 17, text)),
            scroll: label("Scroll speed:", 17, text),
            factor: label("Acceleration factor:", 15, text),
            values: FACTORS.map(|n| Label::new(art, font, &n.to_string(), 15, text)),
            skip_ai: label("Skip AI moves", 15, gold),
            turn_dialog: label("Turn dialog", 15, gold),
            planning_on_start: label("Enable planning mode on start", 15, gold),
            accelerated: label("Accelerated speed", 15, gold),
            save_replays: label("Save replays at the end of scenarios", 15, gold),
            fullscreen: label("Full screen", 15, gold),
            grid: label("Grid overlay", 15, gold),
            close: label("Close", 16, gold),
        }
    }
}

fn caption_y(row: Rect, height: f32) -> f32 {
    row.y + ((row.h - height) / 2.).floor().max(0.)
}

// GUI2 stretches the linked image widget to 72×72. Its canvas draws the
// bitmap at (0, 0) within that widget, after the grid's five-pixel border.
fn category_icon_origin(row: Rect) -> Vec2 {
    row.point() + vec2(5., 5.)
}

pub(crate) fn tiled(rect: Rect, texture: &Texture2D) {
    let mut y = rect.y;
    while y < rect.bottom() {
        let mut x = rect.x;
        while x < rect.right() {
            let w = texture.width().min(rect.right() - x);
            let h = texture.height().min(rect.bottom() - y);
            draw_texture_ex(texture, x, y, WHITE, DrawTextureParams {
                source: Some(Rect::new(0.0, 0.0, w, h)), ..Default::default()
            });
            x += w;
        }
        y += texture.height();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page { General, Hotkeys, Display }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control { GeneralTab, HotkeysTab, DisplayTab, Scroll, SkipAi, Accelerated, Factor, TurnDialog, PlanningOnStart, SaveReplays, Fullscreen, Grid,
    HotkeyFilter, HotkeyList, HotkeyAdd, HotkeyClear, HotkeyDefaults, About, Close }

impl Page {
    fn controls(self) -> &'static [Control] {
        use Control::*;
        match self {
            Self::General => &[GeneralTab, HotkeysTab, DisplayTab, Scroll, SkipAi, Accelerated, Factor, TurnDialog, PlanningOnStart, SaveReplays, About, Close],
            Self::Display => &[GeneralTab, HotkeysTab, DisplayTab, Fullscreen, Grid, About, Close],
            Self::Hotkeys => &[GeneralTab, HotkeysTab, DisplayTab, HotkeyFilter, HotkeyList,
                HotkeyAdd, HotkeyClear, HotkeyDefaults, About, Close],
        }
    }
}

struct Layout { window: Rect, scroll_label_width: f32 }

impl Layout {
    fn new(view: Vec2, scroll_label_width: f32) -> Self {
        // GUI2 centers the window using integer division.
        let size = vec2(793., 610.);
        let pos = ((view - size) * 0.5).floor();
        Self { window: Rect::new(pos.x, pos.y, size.x, size.y), scroll_label_width }
    }

    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(self.window.x + x, self.window.y + y, w, h)
    }

    fn tab(&self, index: usize) -> Rect {
        self.rect(15., 52. + 82. * index as f32, 192., 82.)
    }

    fn control(&self, control: Control) -> Rect {
        use Control::*;
        match control {
            GeneralTab => self.tab(0),
            HotkeysTab => self.tab(1),
            DisplayTab => self.tab(2),
            HotkeyFilter => self.rect(395.,52.,380.,28.),
            HotkeyList => self.rect(217.,90.,558.,411.),
            HotkeyAdd => self.rect(217.,511.,130.,30.),
            HotkeyClear => self.rect(357.,511.,130.,30.),
            HotkeyDefaults => self.rect(647.,511.,128.,30.),
            Scroll => {
                let x = 217. + self.scroll_label_width + 10.;
                self.rect(x, 52., 775. - x, 22.)
            }
            SkipAi => self.rect(217., 93., 557., 19.),
            Accelerated => self.rect(217., 122., 557., 19.),
            TurnDialog => self.rect(217., 246., 557., 19.),
            PlanningOnStart => self.rect(217., 275., 557., 19.),
            SaveReplays => self.rect(217., 373., 557., 19.),
            Factor => self.rect(242., 176., 533., 22.),
            Fullscreen => self.rect(217., 118., 557., 19.),
            Grid => self.rect(217., 303., 557., 19.),
            About => self.rect(15., 566., 25., 25.),
            Close => self.rect(663., 566., 112., 26.),
        }
    }
}

struct WidgetArt {
    backdrop: Texture2D,
    selected: Texture2D,
    icons: Vec<Texture2D>,
    checks: [Texture2D; 4],
    sliders: [Texture2D; 3],
}

impl WidgetArt {
    fn load(root: &Path) -> Result<Self, Box<dyn Error>> {
        let load = |name: &str| load_texture(root, &format!("images/{name}.png"));
        let selected = load("dialogs/selection-background-fancy")?;
        selected.set_filter(FilterMode::Nearest);
        Ok(Self {
            backdrop: load("dialogs/opaque-background")?,
            selected,
            icons: TABS.iter().map(|(_, icon)| load(icon))
                .collect::<Result<_, _>>()?,
            checks: [load("buttons/checkbox")?, load("buttons/checkbox-active")?,
                load("buttons/checkbox-pressed")?, load("buttons/checkbox-active-pressed")?],
            sliders: [load("buttons/sliders/slider")?, load("buttons/sliders/slider-active")?,
                load("buttons/sliders/slider-pressed")?],
        })
    }

    fn frame(&self, layout: &Layout) {
        let r = layout.window;
        draw_rectangle(r.x, r.y, r.w, r.h, Color::from_rgba(16, 22, 35, 255));
        draw_rectangle(r.x + 1., r.y + 1., r.w - 2., r.h - 2., BORDER);
        tiled(Rect::new(r.x + 2., r.y + 2., r.w - 4., r.h - 4.), &self.backdrop);
    }

    fn tabs(&self, captions: &Captions, layout: &Layout, page: Page, focus: Option<Control>) {
        for (i, (label, icon)) in captions.tabs.iter().zip(&self.icons).enumerate() {
            let (active, target) = match i {
                0 => (page == Page::General, Some(Control::GeneralTab)),
                1 => (page == Page::Hotkeys, Some(Control::HotkeysTab)),
                2 => (page == Page::Display, Some(Control::DisplayTab)),
                _ => (false, None),
            };
            let r = layout.tab(i);
            draw_rectangle(r.x, r.y, r.w, r.h, Color::from_rgba(0, 0, 0, 89));
            if active || (target.is_some() && target == focus) {
                let alpha = if active { 255 } else { 191 };
                draw_texture_ex(&self.selected, r.x, r.y, Color::from_rgba(255, 255, 255, alpha),
                    DrawTextureParams { dest_size: Some(r.size()), ..Default::default() });
            }
            if active {
                draw_rectangle(r.x, r.y, 2., r.h, BORDER);
                draw_rectangle(r.x, r.y + 1., 2., r.h - 2., Color::from_rgba(185, 158, 75, 255));
            }
            let at = category_icon_origin(r);
            draw_texture(icon, at.x, at.y, WHITE);
            label.draw_cell(vec2(r.x + 87., caption_y(r, label.size.y)), r.w - 107.);
        }
    }

    fn check(&self, r: Rect, label: &Label, checked: bool, focused: bool) {
        let tex = &self.checks[2 * usize::from(checked) + usize::from(focused)];
        draw_texture(tex, r.x, r.y, WHITE);
        label.draw_cell(vec2(r.x + 25., caption_y(r, label.size.y)), r.w - 25.);
    }

    fn slider(&self, r: Rect, step: u8, max: u8, focus: bool, drag: bool) {
        let x = r.x + ((r.w - 19.) * f32::from(step) / f32::from(max)).round();
        let y = r.y + 11.;
        draw_rectangle(r.x, y, x - r.x, 1., Color::from_rgba(162, 127, 68, 255));
        draw_rectangle(x, y, r.right() - 3. - x, 1., BORDER);
        draw_texture(&self.sliders[if drag { 2 } else { usize::from(focus) }], x, r.y, WHITE);
    }
}

fn pointed_step(r: Rect, x: f32, max: u8) -> u8 {
    (((x - r.x - 8.) / (r.w - 19.)).clamp(0., 1.) * f32::from(max)).round() as u8
}

fn slider_value(control: Control, speed: Speed) -> Option<(u8, u8)> {
    match control {
        Control::Scroll => Some((speed.scroll - 1, 99)),
        Control::Factor => Some((speed.factor, (FACTORS.len() - 1) as u8)),
        _ => None,
    }
}

fn set_step(control: Control, speed: &mut Speed, step: u8) {
    match control {
        Control::Scroll => speed.scroll = step + 1,
        Control::Factor => speed.factor = step,
        _ => {}
    }
}

pub(super) async fn show(
    root: &Path, art: &DialogArt,
    bindings: &mut super::hotkeys::Bindings,
    draw_behind: impl Fn(f32, f32),
) -> Result<(), Box<dyn Error>> {
    use Control::*;
    let skin = WidgetArt::load(root)?;
    let captions = Captions::new(art);
    let mut hotkeys_page = hotkey_list::List::new(root);
    let font = art.font.as_ref();
    let mut speed = Speed::load()?;
    let mut saved_speed = speed;
    let mut fullscreen = display_preferences::load()?;
    let mut grid = display_preferences::grid()?;
    let mut skip_ai = display_preferences::skip_ai_moves()?;
    let mut turn_dialog = display_preferences::turn_dialog()?;
    let mut planning_on_start = display_preferences::planning_on_start()?;
    let mut save_replays = display_preferences::save_replays()?;
    let mut page = Page::General;
    let mut focus = GeneralTab;
    let mut down = None;
    let mut error = None::<String>;
    loop {
        let scale = (screen_width() / 795.).min(screen_height() / 612.).clamp(0.01, 1.);
        let view = vec2(screen_width(), screen_height()) / scale;
        set_camera(&dialog::setup_camera(view.x, view.y));
        draw_behind(view.x, view.y);
        let layout = Layout::new(view, captions.scroll.size.x);
        let controls = page.controls();
        let mouse = Vec2::from(mouse_position()) / scale;
        let hover = controls.iter().copied().find(|&c| layout.control(c).contains(mouse));
        let capture = page == Page::Hotkeys && hotkeys_page.modal();
        if !capture && (is_key_pressed(KeyCode::Tab) || focus != HotkeyList &&
            (is_key_pressed(KeyCode::Up) || is_key_pressed(KeyCode::Down))) {
            let back = is_key_pressed(KeyCode::Up) || is_key_down(KeyCode::LeftShift) || is_key_down(KeyCode::RightShift);
            let index = controls.iter().position(|&c| c == focus).unwrap_or(0);
            focus = controls[(index + if back { controls.len() - 1 } else { 1 }) % controls.len()];
        }
        if !capture && is_mouse_button_pressed(MouseButton::Left) {
            down = hover;
            if let Some(c) = hover { focus = c; }
        }
        let released = is_mouse_button_released(MouseButton::Left);
        if let Some(c) = down && let Some((_, max)) = slider_value(c, speed) {
            set_step(c, &mut speed, pointed_step(layout.control(c), mouse.x, max));
        }
        if down.is_none() && let Some((step, max)) = slider_value(focus, speed) {
            if is_key_pressed(KeyCode::Left) { set_step(focus, &mut speed, step.saturating_sub(1)); }
            if is_key_pressed(KeyCode::Right) { set_step(focus, &mut speed, (step + 1).min(max)); }
            if is_key_pressed(KeyCode::Home) { set_step(focus, &mut speed, 0); }
            if is_key_pressed(KeyCode::End) { set_step(focus, &mut speed, max); }
        }
        let activate = if capture { None } else if released { down.take().filter(|&c| Some(c) == hover) }
            else if is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::Space) { Some(focus) }
            else { None };
        if !capture && is_key_pressed(KeyCode::Escape) || activate == Some(Close) {
            set_default_camera();
            return Ok(());
        }
        let change: io::Result<()> = match activate {
            Some(GeneralTab) => { page = Page::General; Ok(()) }
            Some(HotkeysTab) => {
                page = Page::Hotkeys;
                while get_char_pressed().is_some() {}
                Ok(())
            }
            Some(DisplayTab) => { page = Page::Display; Ok(()) }
            Some(Accelerated) => { speed.accelerated = !speed.accelerated; Ok(()) }
            Some(SkipAi) => display_preferences::save_skip_ai_moves(!skip_ai).map(|()| skip_ai = !skip_ai),
            Some(TurnDialog) => display_preferences::set_turn_dialog(!turn_dialog).map(|()| turn_dialog = !turn_dialog),
            Some(PlanningOnStart) => display_preferences::set_planning_on_start(!planning_on_start)
                .map(|()| planning_on_start = !planning_on_start),
            Some(SaveReplays) => display_preferences::set_save_replays(!save_replays).map(|()| save_replays = !save_replays),
            Some(Grid) => display_preferences::save_grid(!grid).map(|()| grid = !grid),
            Some(Fullscreen) => display_preferences::save(!fullscreen).map(|()| {
                // The title and battle settings dialogs operate on the same window.
                thread_local! {
                    static WINDOWED_SIZE: std::cell::Cell<Option<Vec2>> = const { std::cell::Cell::new(None) };
                }
                if !fullscreen { WINDOWED_SIZE.set(Some(vec2(screen_width(), screen_height()))); }
                fullscreen = !fullscreen;
                set_fullscreen(fullscreen);
                if !fullscreen {
                    let size = WINDOWED_SIZE.get().unwrap_or_else(|| {
                        let (w, h) = crate::desktop::window::initial_size();
                        vec2(w as f32, h as f32)
                    });
                    request_new_screen_size(size.x, size.y);
                }
            }),
            _ => Ok(()),
        };
        if let Err(e) = change { error = Some(e.to_string()); }
        if down.is_none() && speed != saved_speed {
            match speed.save() {
                Ok(()) => { saved_speed = speed; error = None; }
                Err(e) => { speed = saved_speed; error = Some(e.to_string()); }
            }
        }
        skin.frame(&layout);
        let window = layout.window;
        captions.title.draw(window.point() + vec2(15., 15.));
        let highlight = hover.or(Some(focus));
        skin.tabs(&captions, &layout, page, highlight);
        match page {
            Page::Hotkeys => {
                if let Err(e) = hotkeys_page.draw(bindings, art, &skin, &layout, mouse, focus, activate) {
                    error = Some(e.to_string());
                }
            }
            Page::General => {
                captions.scroll.draw(vec2(window.x + 217., caption_y(layout.control(Scroll), captions.scroll.size.y)));
                skin.check(layout.control(SkipAi), &captions.skip_ai, skip_ai, highlight == Some(SkipAi));
                skin.check(layout.control(TurnDialog), &captions.turn_dialog, turn_dialog, highlight == Some(TurnDialog));
                skin.check(layout.control(PlanningOnStart), &captions.planning_on_start,
                    planning_on_start, highlight == Some(PlanningOnStart));
                skin.check(layout.control(SaveReplays), &captions.save_replays,
                    save_replays, highlight == Some(SaveReplays));
                skin.check(layout.control(Accelerated), &captions.accelerated, speed.accelerated, highlight == Some(Accelerated));
                let factor = window.point() + vec2(242., 152.);
                captions.factor.draw(factor);
                captions.values[usize::from(speed.factor)].draw(factor + vec2(captions.factor.size.x + 5., 0.));
                for control in [Scroll, Factor] {
                    let (step, max) = slider_value(control, speed).unwrap();
                    skin.slider(layout.control(control), step, max, highlight == Some(control), down == Some(control));
                }
            }
            Page::Display => {
                skin.check(layout.control(Fullscreen), &captions.fullscreen, fullscreen, highlight == Some(Fullscreen));
                skin.check(layout.control(Grid), &captions.grid, grid, highlight == Some(Grid));
            }
        }
        if let Some(message) = &error {
            let message = dialog::fit(font, message.clone(), window.w - 190., 15);
            dialog::text(font, &message, window.x + 53., window.bottom() - 24., 15, Color::from_rgba(255, 140, 135, 255));
        }
        art.about.draw_icon(layout.control(About), highlight == Some(About), down == Some(About) && hover == down);
        let close = layout.control(Close);
        art.button_frame(close, highlight == Some(Close), down == Some(Close) && hover == down);
        captions.close.draw((close.center() - captions.close.size / 2.).floor() - vec2(0., 1.));
        set_default_camera();
        next_frame().await;
        if activate == Some(About) {
            version::show(root, art).await?;
            next_frame().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preference_rows_align_label_tops_and_use_the_native_sound_icon() {
        let layout = Layout::new(vec2(1200., 820.), 94.);
        assert_eq!(caption_y(layout.tab(0), 21.), 187.);
        assert_eq!(caption_y(layout.control(Control::Accelerated), 19.), 227.);
        assert_eq!(caption_y(layout.control(Control::SkipAi), 22.), 198.);
        assert_eq!(TABS[3], ("Sound", "icons/icon-music"));
    }

    #[test]
    fn general_category_icon_uses_the_padded_widget_origin() {
        let row = Layout::new(vec2(1200., 820.), 94.).tab(0);
        assert_eq!(category_icon_origin(row), vec2(223., 162.));
    }

    #[test]
    fn native_default_page_places_tabs_and_interactive_sliders() {
        let layout = Layout::new(vec2(1200., 820.), 94.);
        assert_eq!(layout.window, Rect::new(203., 105., 793., 610.));
        assert_eq!(layout.control(Control::DisplayTab), Rect::new(218., 321., 192., 82.));
        let scroll = layout.control(Control::Scroll);
        assert_eq!(scroll, Rect::new(524., 157., 454., 22.));
        assert_eq!(pointed_step(scroll, scroll.x, 99), 0);
        assert_eq!(pointed_step(scroll, scroll.right(), 99), 99);
        let factor = layout.control(Control::Factor);
        let mut speed = Speed::default();
        set_step(Control::Factor, &mut speed, pointed_step(factor, 780., 11));
        assert_eq!(speed.factor, 7);
        assert!(Page::General.controls().contains(&Control::Scroll));
        assert!(Page::General.controls().contains(&Control::SkipAi));
        assert!(Page::General.controls().contains(&Control::SaveReplays));
        assert!(Page::General.controls().contains(&Control::PlanningOnStart));
        assert_eq!(layout.control(Control::PlanningOnStart), Rect::new(420.,380.,557.,19.));
        assert_eq!(layout.control(Control::SaveReplays), Rect::new(420.,478.,557.,19.));
        assert_eq!(layout.control(Control::SkipAi), Rect::new(420.,198.,557.,19.));
        assert!(Page::Display.controls().contains(&Control::Fullscreen));
        assert!(!Page::Display.controls().contains(&Control::Factor));
    }
}
