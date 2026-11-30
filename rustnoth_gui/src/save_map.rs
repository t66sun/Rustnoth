//! The Save Map As browser uses the file_dialog.cfg canvas and editor map format.
use crate::{
    dialog,
    editor::files,
    render::{self, Label},
    title_screen::{self, button_canvas::State, locale::Locale},
};
use macroquad::prelude::*;
use std::{
    error::Error,
    fs, io,
    path::{Path, PathBuf},
};

fn contents(folder: &Path) -> io::Result<Vec<(String, PathBuf, bool)>> {
    let mut rows = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let path = entry.path();
        let dir = path.is_dir();
        if dir || path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("map")) {
            rows.push((entry.file_name().to_string_lossy().into_owned(), path, dir));
        }
    }
    rows.sort_by_cached_key(|(name, _, dir)| (!*dir, name.to_lowercase()));
    if let Some(parent) = folder.parent() {
        rows.insert(0, ("..".into(), parent.to_owned(), true));
    }
    Ok(rows)
}

pub(super) async fn show(root: &Path, locale: &Locale, font: Option<&Font>, map: &str) -> Result<bool, Box<dyn Error>> {
    let profile = crate::display_preferences::config_directory()?;
    let mut folder = profile.join("editor/maps");
    fs::create_dir_all(&folder)?;
    let mut places =
        vec![(locale.ui("Game data").to_owned(), root.to_owned()), (locale.ui("User data").to_owned(), profile)];
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        places.push((locale.ui("Home").into(), home.into()));
    }
    #[cfg(windows)]
    for letter in b'C'..=b'Z' {
        let drive = format!("{}:/", char::from(letter));
        if Path::new(&drive).is_dir() {
            places.push((drive.clone(), PathBuf::from(drive)));
        }
    }
    #[cfg(not(windows))]
    places.push(("/".into(), PathBuf::from("/")));
    let board = dialog::Backdrop::capture(FilterMode::Nearest);
    let panel_art = render::load_texture(&root.join("images/dialogs/opaque-background.png"), None);
    let selected_art = render::load_texture(&root.join("images/dialogs/selection-background.png"), None);
    let buttons = title_screen::ButtonBacking::load(root)?;
    #[cfg(windows)]
    let renderer = title_screen::tip_pango::Text::load(root, locale.game("Lato"));
    let caption = |s: &str, size, rgb, width| {
        Label::new(
            s,
            false,
            size,
            rgb,
            width,
            font,
            #[cfg(windows)]
            renderer.as_ref(),
        )
    };
    let gold = [186, 172, 125];
    let title = caption(locale.game("Save Map As"), 22, gold, 650.);
    let places_label = caption(locale.ui("Places"), 15, gold, 125.);
    let file_label = caption(locale.ui("File:"), 17, [215; 3], 125.);
    let actions = ["Save", "Cancel"].map(|k| caption(locale.ui(k), 16, gold, 112.));
    let bookmarks: Vec<_> = places.iter().map(|(s, _)| caption(s, 17, [215; 3], 120.)).collect();
    let mut name = String::new();
    let mut replace = false;
    let mut previous_name = String::new();
    let mut name_label = caption(".map", 17, [215; 3], 600.);
    next_frame().await;
    while get_char_pressed().is_some() {}
    'directory: loop {
        let rows = contents(&folder)?;
        let labels: Vec<_> = rows.iter().map(|(name, _, _)| caption(name, 17, [215; 3], 510.)).collect();
        let mut tail = folder.to_string_lossy().into_owned();
        while measure_text(&tail, font, 15, 1.).width > 520. {
            let Some((index, _)) = tail.char_indices().nth(1) else { break };
            tail.drain(..index);
        }
        let path_label = caption(&tail, 15, gold, 540.);
        let mut first = 0usize;
        let mut selected = None;
        let mut last_click = None;
        loop {
            set_default_camera();
            let screen = vec2(screen_width(), screen_height());
            draw_texture_ex(
                board.texture(),
                0.,
                0.,
                WHITE,
                DrawTextureParams { dest_size: Some(screen), flip_y: true, ..Default::default() },
            );
            let scale = (screen.x / 710.).min(screen.y / 760.).clamp(0.01, 1.);
            let canvas = screen / scale;
            set_camera(&dialog::setup_camera(canvas.x, canvas.y));
            let origin = ((canvas - vec2(700., 750.)) / 2.).floor();
            let panel = Rect::new(origin.x, origin.y, 700., 750.);
            let rect = |x, y, w, h| Rect::new(origin.x + x, origin.y + y, w, h);
            draw_rectangle(panel.x, panel.y, panel.w, panel.h, Color::from_rgba(16, 22, 35, 255));
            if let Some(texture) = &panel_art {
                title_screen::tiled(panel, texture);
            }
            draw_rectangle_lines(panel.x + 1., panel.y + 1., 698., 748., 1., Color::from_rgba(114, 79, 46, 255));
            title.draw(origin + vec2(15., 16.), 0., 35., font);
            places_label.draw(origin + vec2(15., 52.), 0., 24., font);
            path_label.draw(origin + vec2(148., 52.), 0., 24., font);
            let mouse = Vec2::from(mouse_position()) / scale;
            let click = is_mouse_button_released(MouseButton::Left);
            for (i, label) in bookmarks.iter().enumerate() {
                let r = rect(15., 80. + 31. * i as f32, 119., 31.);
                label.draw(r.point() + vec2(8., 4.), 0., 25., font);
                if click && r.contains(mouse) {
                    folder = places[i].1.clone();
                    next_frame().await;
                    continue 'directory;
                }
            }
            let list = rect(142., 80., 540., 525.);
            if list.contains(mouse) && mouse_wheel().1 != 0. {
                first = first
                    .saturating_add_signed(if mouse_wheel().1 > 0. { -3 } else { 3 })
                    .min(rows.len().saturating_sub(16));
            }
            for (i, label) in labels.iter().enumerate().skip(first).take(16) {
                let r = rect(142., 80. + 31. * (i - first) as f32, 540., 31.);
                if selected == Some(i) || selected.is_none() && i == 0 {
                    if let Some(bg) = &selected_art {
                        draw_texture_ex(
                            bg,
                            r.x,
                            r.y,
                            WHITE,
                            DrawTextureParams { dest_size: Some(r.size()), ..Default::default() },
                        );
                    }
                    draw_rectangle_lines(r.x, r.y, r.w, r.h, 1., Color::from_rgba(173, 148, 83, 255));
                }
                label.draw(r.point() + vec2(12., 4.), 0., 24., font);
                if click && r.contains(mouse) {
                    let now = get_time();
                    if rows[i].2 && last_click.is_some_and(|(j, t)| i == j && now - t < 0.45) {
                        folder = rows[i].1.clone();
                        next_frame().await;
                        continue 'directory;
                    }
                    selected = Some(i);
                    last_click = Some((i, now));
                    if !rows[i].2 {
                        name = rows[i].0.clone();
                        replace = true;
                    }
                }
            }
            if (is_key_down(KeyCode::LeftControl) || is_key_down(KeyCode::RightControl)) && is_key_pressed(KeyCode::A) {
                replace = true;
            }
            if is_key_pressed(KeyCode::Backspace) {
                if replace {
                    name.clear();
                    replace = false;
                } else {
                    name.pop();
                }
            }
            while let Some(c) = get_char_pressed() {
                if !c.is_control() {
                    if replace {
                        name.clear();
                        replace = false;
                    }
                    name.push(c);
                }
            }
            let field = rect(58., 665., 624., 31.);
            draw_rectangle(field.x, field.y, field.w, field.h, BLACK);
            draw_rectangle_lines(field.x, field.y, field.w, field.h, 1., Color::from_rgba(168, 146, 91, 255));
            file_label.draw(origin + vec2(15., 669.), 0., 24., font);
            if previous_name != name {
                name_label = caption(if name.is_empty() { ".map" } else { &name }, 17, [215; 3], 606.);
                previous_name.clone_from(&name);
            }
            name_label.draw(field.point() + vec2(4., 4.), 0., 25., font);
            let mut accept = is_key_pressed(KeyCode::Enter);
            let mut cancel = is_key_pressed(KeyCode::Escape);
            for (i, label) in actions.iter().enumerate() {
                let r = rect(448. + 122. * i as f32, 705., 112., 27.);
                let state = if !r.contains(mouse) {
                    State::Enabled
                } else if is_mouse_button_down(MouseButton::Left) {
                    State::Pressed
                } else {
                    State::Focused
                };
                buttons[state as usize].draw(r, state);
                label.draw((r.center() - label.size / 2.).floor(), 0., r.h, font);
                if click && r.contains(mouse) {
                    if i == 0 {
                        accept = true;
                    } else {
                        cancel = true;
                    }
                }
            }
            set_default_camera();
            if cancel {
                next_frame().await;
                return Ok(false);
            }
            if accept && !name.trim().is_empty() {
                let path = files::destination(&folder, name.trim())?;
                let overwrite = path.exists();
                if !overwrite || crate::end_turn::confirm(root, locale, "Overwrite the existing file?").await {
                    files::store(&path, map, overwrite)?;
                    return Ok(true);
                }
            }
            next_frame().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_lite::{hex::Hex, map::editor::EditableMap};

    #[test]
    fn saved_battle_map_appears_in_the_file_browser_and_opens_in_the_editor() {
        let folder = std::env::temp_dir().join(format!("rustnoth-battle-map-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = files::destination(&folder, "Freelands").unwrap();
        let data = "Xv, Xv, Xv\nXv, 1 Kh, Xv\nXv, Xv, Xv\n";
        files::store(&path, data, false).unwrap();
        assert_eq!(contents(&folder).unwrap()[1], ("Freelands.map".into(), path.clone(), false));
        assert!(files::store(&path, "replacement", false).is_err());
        let doc = EditableMap::parse(fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(doc.map().special_location("1"), Some(Hex { x: 0, y: 0 }));
        fs::remove_dir_all(folder).unwrap();
    }
}
