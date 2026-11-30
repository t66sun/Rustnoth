use crate::{dialog, render, title_screen::{self, button_canvas::{self, State}, locale::Locale}};
use macroquad::prelude::*;
use std::path::Path;

pub(crate) async fn unit_name(root: &Path, locale: &Locale, font: Option<&Font>, initial: &str) -> Option<String> {
    edit(root, locale, font, initial, None).await
}

pub(crate) async fn map_label(root: &Path, locale: &Locale, font: Option<&Font>, initial: &str,
    mut team_only: bool) -> Option<(String, bool)> {
    let text = edit(root, locale, font, initial, Some(&mut team_only)).await?;
    Some((text, team_only))
}

async fn edit(root: &Path, locale: &Locale, font: Option<&Font>, initial: &str,
    mut team_only: Option<&mut bool>) -> Option<String> {
    let background = dialog::Backdrop::capture(FilterMode::Nearest);
    let panel_texture = render::load_texture(&root.join("images/dialogs/opaque-background.png"), None);
    let buttons = ["", "-active", "-pressed"].map(|suffix|
        render::load_texture(&root.join(format!("images/buttons/button_normal/background{suffix}.png")), None));
    let mut value = initial.to_owned();
    let mut cursor = value.len();
    let mut select_all = false;
    let mut focus = 0;
    let mut pressed = None;
    #[cfg(windows)]
    let renderer = title_screen::tip_pango::Text::load(root, locale.game("Lato"));
    let caption = |text: &str, size, color| render::Label::new(text, false, size, color, 500., font,
        #[cfg(windows)] renderer.as_ref());
    let field_width = |text: &str| {
        if text.is_empty() { return 0.; }
        #[cfg(windows)]
        if let Some(renderer) = &renderer { return f32::from(renderer.text_width(text, 17)); }
        measure_text(text, font, 17, 1.).width
    };
    let gold = [186, 172, 125];
    let (title, field) = if team_only.is_some() {
        (locale.ui("Place Label"), locale.ui("Label:"))
    } else {
        (locale.game("Rename Unit"), locale.game("Name:"))
    };
    let title = caption(title, 22, gold);
    let field_name = caption(field, 17, [215; 3]);
    let checkbox = team_only.is_some().then(|| {
        let textures = ["checkbox", "checkbox-active", "checkbox-pressed", "checkbox-active-pressed"]
            .map(|name| render::load_texture(&root.join(format!("images/buttons/{name}.png")), None));
        (textures, caption(locale.ui("Team only"), 15, gold))
    });
    let titles = ["OK", "Cancel"].map(|s| caption(locale.ui(s), 16, gold));
    let mut field_text: Option<(String, render::Label)> = None;
    let panel_size = vec2(292. + field_name.size.x, if checkbox.is_some() { 164. } else { 134. });
    let ok_focus = 1 + usize::from(checkbox.is_some());
    let focus_count = ok_focus + 2;
    let mut first = 0;
    next_frame().await;
    while get_char_pressed().is_some() {}
    loop {
        let screen = vec2(screen_width(), screen_height());
        let scale = (screen.x / panel_size.x).min(screen.y / panel_size.y).min(1.);
        let canvas = screen / scale.max(0.01);
        let origin = ((canvas - panel_size) / 2.).floor();
        let panel = Rect::new(origin.x, origin.y, panel_size.x, panel_size.y);
        set_camera(&dialog::setup_camera(canvas.x, canvas.y));
        draw_texture_ex(background.texture(), 0., 0., WHITE, DrawTextureParams {
            dest_size: Some(canvas), flip_y: true, ..Default::default()
        });
        draw_rectangle(panel.x, panel.y, panel.w, panel.h, Color::from_rgba(114, 79, 46, 255));
        let inset = Rect::new(panel.x + 1., panel.y + 1., panel.w - 2., panel.h - 2.);
        if let Some(tex) = &panel_texture { title_screen::tiled(inset, tex); }
        else { draw_rectangle(inset.x, inset.y, inset.w, inset.h, DARKGRAY); }
        title.draw(origin + vec2(15., 15.), 0., title.size.y, font);
        let pointer = Vec2::from(mouse_position()) / scale.max(0.01);
        let field = Rect::new(panel.right() - 268., panel.y + 52., 250., 30.);
        let check = Rect::new(panel.x + 15., panel.y + 90., panel.w - 30., 23.);
        let ok = Rect::new(panel.right() - 252., panel.bottom() - 44., 112., 26.);
        let cancel = Rect::new(ok.right() + 10., ok.y, ok.w, ok.h);
        if is_key_pressed(KeyCode::Tab) {
            let reverse = is_key_down(KeyCode::LeftShift) || is_key_down(KeyCode::RightShift);
            focus = (focus + if reverse { focus_count - 1 } else { 1 }) % focus_count;
        }
        let click = is_mouse_button_pressed(MouseButton::Left);
        if click && field.contains(pointer) {
            focus = 0;
            select_all = false;
            let target = pointer.x - field.x - 5.;
            cursor = first;
            for ch in value[first..].chars() {
                let next = cursor + ch.len_utf8();
                if (field_width(&value[first..cursor]) + field_width(&value[first..next])) / 2. > target { break; }
                cursor = next;
            }
        }
        if let Some(team) = team_only.as_deref_mut()
            && (click && check.contains(pointer) || focus == 1 && is_key_pressed(KeyCode::Space)) {
            focus = 1;
            *team = !*team;
        }
        if focus == 0 {
            let ctrl = is_key_down(KeyCode::LeftControl) || is_key_down(KeyCode::RightControl)
                || is_key_down(KeyCode::LeftSuper) || is_key_down(KeyCode::RightSuper);
            if ctrl && is_key_pressed(KeyCode::A) { select_all = true; }
            let prev = value[..cursor].char_indices().next_back().map_or(0, |(i, _)| i);
            let next = value[cursor..].chars().next().map_or(cursor, |ch| cursor + ch.len_utf8());
            if is_key_pressed(KeyCode::Left) { cursor = if select_all { 0 } else { prev }; select_all = false; }
            if is_key_pressed(KeyCode::Right) { cursor = if select_all { value.len() } else { next }; select_all = false; }
            if is_key_pressed(KeyCode::Home) { cursor = 0; select_all = false; }
            if is_key_pressed(KeyCode::End) { cursor = value.len(); select_all = false; }
            if is_key_pressed(KeyCode::Backspace) || is_key_pressed(KeyCode::Delete) {
                if select_all { value.clear(); cursor = 0; select_all = false; }
                else if is_key_pressed(KeyCode::Backspace) {
                    if let Some((from, _)) = value[..cursor].char_indices().next_back() {
                        value.drain(from..cursor); cursor = from;
                    }
                } else if cursor < value.len() { value.remove(cursor); }
            }
            while let Some(ch) = get_char_pressed() {
                if !ctrl && !ch.is_control() {
                    if select_all { value.clear(); cursor = 0; select_all = false; }
                    value.insert(cursor, ch);
                    cursor += ch.len_utf8();
                }
            }
        } else {
            while get_char_pressed().is_some() {}
        }
        field_name.draw(vec2(panel.x + 15., field.center().y - field_name.size.y/2.), 0., field_name.size.y, font);
        draw_rectangle(field.x, field.y, field.w, field.h, Color::from_rgba(15, 24, 36, 255));
        draw_rectangle_lines(field.x, field.y, field.w, field.h, 1., if focus == 0 { dialog::GOLD } else { GRAY });
        // Horizontal scrolling keeps the caret visible even for long Unicode labels.
        first = cursor;
        for (i, _) in value[..cursor].char_indices().rev() {
            if field_width(&value[i..cursor]) > field.w - 14. { break; }
            first = i;
        }
        let mut end = cursor;
        for ch in value[cursor..].chars() {
            let next = end + ch.len_utf8();
            if field_width(&value[first..next]) > field.w - 12. { break; }
            end = next;
        }
        if focus == 0 && select_all {
            draw_rectangle(field.x + 5., field.y + 3., field_width(&value[first..end]),
                field.h - 6., Color::from_rgba(21, 53, 80, 255));
        }
        let visible = &value[first..end];
        if field_text.as_ref().is_none_or(|(last, _)| last != visible) {
            field_text = Some((visible.to_owned(), caption(visible, 17, [215; 3])));
        }
        let display = &field_text.as_ref().unwrap().1;
        display.draw(vec2(field.x + 5., field.center().y - display.size.y/2.), 0., field.h, font);
        if focus == 0 && !select_all && get_time().fract() < 0.65 {
            draw_rectangle(field.x + 5. + field_width(&value[first..cursor]),
                field.y + 5., 1., field.h - 10., WHITE);
        }
        if let Some((checks, team_name)) = &checkbox && let Some(team) = team_only.as_deref() {
            if let Some(tex) = &checks[2 * usize::from(*team) + usize::from(check.contains(pointer) || focus == 1)] {
                draw_texture(tex, check.x, check.center().y - tex.height()/2., WHITE);
            }
            team_name.draw(vec2(check.x + 25., check.center().y - team_name.size.y/2.), 0., team_name.size.y, font);
        }
        let hovered = [ok, cancel].iter().position(|r| r.contains(pointer));
        if click { pressed = hovered; }
        for (i, r) in [ok, cancel].into_iter().enumerate() {
            let state = if hovered == Some(i) && pressed == Some(i) { State::Pressed }
                else if hovered == Some(i) || focus == i + ok_focus { State::Focused } else { State::Enabled };
            if let Some(tex) = &buttons[state as usize] { button_canvas::draw(r, tex, state); }
            let label = &titles[i];
            label.draw((r.center() - label.size/2.).floor(), 0., label.size.y, font);
        }
        let clicked = if is_mouse_button_released(MouseButton::Left) { pressed.take().filter(|p| Some(*p) == hovered) } else { None };
        let enter = is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter);
        let activate = enter || focus >= ok_focus && is_key_pressed(KeyCode::Space);
        set_default_camera();
        if clicked == Some(1) || is_key_pressed(KeyCode::Escape) || activate && focus == ok_focus + 1 { return None; }
        if clicked == Some(0) || activate { return Some(value); }
        next_frame().await;
    }
}
