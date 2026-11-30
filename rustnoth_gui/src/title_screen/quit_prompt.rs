//! Quit confirmation uses the yes/no layout of data/gui/window/message.cfg.
use super::{ButtonBacking, button_canvas, centered, locale::Locale, title_fonts};
use crate::{dialog::Backdrop, render::{Label, load_texture}};
use macroquad::prelude::*;
use std::{error::Error, path::Path};

fn response(escape: bool, accept: bool, focus: Option<usize>, clicked: Option<usize>) -> Option<bool> {
    if escape { return Some(false); }
    if accept { return Some(focus.unwrap_or(0) == 0); }
    clicked.map(|button| button == 0)
}

pub(crate) async fn confirm_quit(root: &Path, locale: &Locale) -> Result<bool, Box<dyn Error>> {
    let board = Backdrop::capture(FilterMode::Nearest);
    let buttons = ButtonBacking::load(root)?;
    let panel = load_texture(&root.join("images/dialogs/translucent65-background.png"), None);
    let (font, _) = title_fonts(root, &locale.effective);
    let font = font.as_ref();
    #[cfg(windows)]
    let renderer = super::tip_pango::Text::load(root, locale.game("Lato"));
    let gold = [186, 172, 125];
    let label = |text: &str, size, rgb| Label::new(text, false, size, rgb, 747., font,
        #[cfg(windows)] renderer.as_ref());
    let title = label(locale.game("Quit"), 22, gold);
    let body = label(locale.game("Do you really want to quit?"), 17, [215; 3]);
    let choices = [locale.ui("Yes"), locale.ui("No")].map(|text| label(text, 16, gold));
    let mut selection = None;
    let mut pressed = None;
    next_frame().await;
    loop {
        let view = vec2(screen_width(), screen_height());
        let large = view.x >= 1200. && view.y >= 900.;
        let width = if large { 128. } else { 112. };
        let height = if large { 30. } else { 26. };
        let w = (width * 2. + 43_f32).max(body.size.x + 33.).max(title.size.x + 33.);
        let h = title.size.y + body.size.y + height + 53.;
        let scale = (view.x / w).min(view.y / h).min(1.).max(0.01);
        let canvas = view / scale;
        let rect = centered(canvas, vec2(w, h));
        set_camera(&crate::dialog::setup_camera(canvas.x, canvas.y));
        draw_texture_ex(board.texture(), 0., 0., WHITE, DrawTextureParams {
            dest_size: Some(canvas), flip_y: true, ..Default::default()
        });
        draw_rectangle_lines(rect.x + 0.5, rect.y + 0.5, w - 1., h - 1., 1., Color::from_rgba(16,22,35,255));
        draw_rectangle_lines(rect.x + 1.5, rect.y + 1.5, w - 3., h - 3., 1., Color::from_rgba(114,79,46,255));
        let inner = Rect::new(rect.x + 2., rect.y + 2., w - 4., h - 4.);
        if let Some(tile) = &panel { super::tiled(inner, tile); }
        else { draw_rectangle(inner.x, inner.y, inner.w, inner.h, Color::from_rgba(0,0,0,166)); }
        let pos = rect.point() + vec2(15., 15.);
        title.draw(pos, 0., title.size.y, font);
        body.draw(pos + vec2(0., title.size.y + 10.), 0., body.size.y, font);
        let no = Rect::new(rect.right() - width - 18., rect.bottom() - height - 18., width, height);
        let yes = Rect::new(no.x - width - 10., no.y, width, height);
        let pointer = Vec2::from(mouse_position()) / scale;
        let hover = [yes, no].iter().position(|r| r.contains(pointer));
        if is_mouse_button_pressed(MouseButton::Left) { pressed = hover; }
        if is_key_pressed(KeyCode::Tab) || is_key_pressed(KeyCode::Left) || is_key_pressed(KeyCode::Right) {
            selection = Some(1 - selection.unwrap_or(0));
        }
        for (index, r) in [yes, no].into_iter().enumerate() {
            use button_canvas::State::*;
            let state = if hover == Some(index) && pressed == hover { Pressed }
                else if hover == Some(index) || selection == Some(index) { Focused } else { Enabled };
            buttons[state as usize].draw(r, state);
            let label = &choices[index];
            label.draw((r.center() - label.size * 0.5).floor(), 0., label.size.y, font);
        }
        set_default_camera();
        let clicked = if is_mouse_button_released(MouseButton::Left) {
            pressed.take().filter(|index| Some(*index) == hover)
        } else { None };
        let accept = [KeyCode::Enter, KeyCode::KpEnter, KeyCode::Space].into_iter().any(is_key_pressed);
        if let Some(answer) = response(is_key_pressed(KeyCode::Escape), accept, selection, clicked) {
            return Ok(answer);
        }
        next_frame().await;
    }
}

#[test]
fn quit_prompt_requires_confirmation_and_escape_or_no_keeps_the_game() {
    assert_eq!(response(false, false, None, None), None);
    assert_eq!(response(true, false, Some(0), None), Some(false));
    assert_eq!(response(false, true, Some(1), None), Some(false));
    assert_eq!(response(false, false, None, Some(1)), Some(false));
    assert_eq!(response(false, true, None, None), Some(true));
    assert_eq!(response(false, false, None, Some(0)), Some(true));
}
