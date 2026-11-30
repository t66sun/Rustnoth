use crate::{
    dialog,
    render::{self, Label},
    title_screen::{self, locale::Locale},
};
use engine_lite::{
    wml::{self, Node},
    wml_emit,
};
use macroquad::prelude::*;
use rustnoth_gui::save_replay::{invalid, set};
use std::{
    error::Error,
    fs, io,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Default)]
pub(super) struct Log(Vec<Line>);

pub(super) struct Line {
    step: usize,
    side: usize,
    time: u64,
    speaker: String,
    text: String,
}

impl Line {
    pub fn display(&self) -> String {
        let time = UNIX_EPOCH
            .checked_add(Duration::from_secs(self.time))
            .and_then(crate::desktop::local_date)
            .map_or_else(String::new, |t| format!("[{:02}:{:02}] ", t.tm_hour, t.tm_min));
        format!("{time}<{}> {}", self.speaker, self.text)
    }
}

impl Log {
    pub fn send(&mut self, step: usize, side: usize, speaker: String, text: String) -> &Line {
        let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        self.0.push(Line { step, side, time, speaker, text });
        self.0.last().unwrap()
    }

    pub(super) fn visible(&self, step: usize, query: &str) -> Vec<&Line> {
        let query = query.to_lowercase();
        self.0
            .iter()
            .filter(|line| {
                line.step <= step
                    && (query.is_empty()
                        || line.text.to_lowercase().contains(&query)
                        || line.speaker.to_lowercase().contains(&query))
            })
            .collect()
    }

    pub fn save(&self, dir: &Path, last_step: usize) -> io::Result<()> {
        if self.0.is_empty() {
            return Ok(());
        }
        let mut record = Node::default();
        for line in &self.0 {
            let mut data = Node::default();
            set(&mut data, "step", line.step.min(last_step));
            set(&mut data, "side", line.side);
            set(&mut data, "time", line.time);
            set(&mut data, "speaker", &line.speaker);
            set(&mut data, "message", &line.text);
            record.children.push(("speak".into(), data));
        }
        wml_emit::write_translatable_config(fs::File::create(dir.join("chat.cfg"))?, &record)
    }

    pub fn load(dir: &Path) -> Result<Self, Box<dyn Error>> {
        let source = match fs::read(dir.join("chat.cfg")) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        let mut lines = Vec::new();
        for (tag, data) in wml::parse(source)?.children {
            if tag != "speak" {
                return Err(invalid("Invalid chat entry").into());
            }
            let field = |key| data.attribute(key).ok_or_else(|| invalid("Missing chat field"));
            lines.push(Line {
                step: field("step")?.parse()?,
                side: field("side")?.parse()?,
                time: field("time")?.parse()?,
                speaker: field("speaker")?.into(),
                text: field("message")?.into(),
            });
        }
        Ok(Self(lines))
    }

    pub async fn show(
        &self,
        root: &Path,
        locale: &Locale,
        font: Option<&Font>,
        step: usize,
    ) -> Result<(), Box<dyn Error>> {
        let board = dialog::Backdrop::capture(FilterMode::Nearest);
        let panel = render::load_texture(&root.join("images/dialogs/opaque-background.png"), None);
        let buttons = title_screen::ButtonBacking::load(root)?;
        let copy_icon = render::load_texture(&root.join("images/icons/action/copy_25.png"), None);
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
        let title = caption(locale.ui("Chat Log"), 22, gold, 700.);
        let page_label = caption(locale.ui("Page:"), 17, [215; 3], 90.);
        let close_label = caption(locale.ui("Close"), 16, gold, 112.);
        let mut query = String::new();
        let mut replace = false;
        let mut matching = self.visible(step, "");
        let mut page = matching.len().saturating_sub(1) / 100;
        let mut scroll = 0.;
        let mut cached = None;
        next_frame().await;
        while get_char_pressed().is_some() {}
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
            let scale = (screen.x / 808.).min(screen.y / 608.).clamp(0.01, 1.);
            let canvas = screen / scale;
            set_camera(&dialog::setup_camera(canvas.x, canvas.y));
            let origin = ((canvas - vec2(800., 600.)) / 2.).floor();
            let rect = |x, y, w, h| Rect::new(origin.x + x, origin.y + y, w, h);
            let frame = rect(0., 0., 800., 600.);
            draw_rectangle(frame.x, frame.y, frame.w, frame.h, Color::from_rgba(16, 22, 35, 255));
            if let Some(bg) = &panel {
                title_screen::tiled(frame, bg);
            }
            draw_rectangle_lines(frame.x + 1., frame.y + 1., 798., 598., 1., Color::from_rgba(114, 79, 46, 255));
            title.draw(origin + vec2(15., 15.), 0., 34., font);
            page_label.draw(origin + vec2(15., 54.), 0., 26., font);
            let point = Vec2::from(mouse_position()) / scale;
            let click = is_mouse_button_released(MouseButton::Left);
            let search = rect(531., 51., 251., 31.);
            let body = rect(16., 92., 768., 454.);
            for r in [search, body] {
                draw_rectangle(r.x, r.y, r.w, r.h, Color::from_rgba(0, 0, 0, 105));
            }
            draw_rectangle_lines(search.x, search.y, search.w, search.h, 1., dialog::GOLD);
            if edit_line(&mut query, &mut replace) {
                matching = self.visible(step, &query);
                page = 0;
                scroll = 0.;
            }
            let back = rect(362., 53., 26., 25.);
            let next = rect(389., 53., 26., 25.);
            let slider = rect(67., 55., 241., 24.);
            let pages = matching.len().max(1).div_ceil(100);
            let old_page = page;
            if click && back.contains(point) || is_key_pressed(KeyCode::PageUp) {
                page = page.saturating_sub(1);
            }
            if click && next.contains(point) || is_key_pressed(KeyCode::PageDown) {
                page = (page + 1).min(pages - 1);
            }
            if is_mouse_button_down(MouseButton::Left) && slider.contains(point) {
                page = (((point.x - slider.x) / slider.w) * (pages - 1) as f32).round() as usize;
            }
            if page != old_page {
                scroll = 0.;
            }
            let key = (query.clone(), page);
            if cached.as_ref().is_none_or(|(prior, _, _, _)| prior != &key) {
                let text = matching
                    .iter()
                    .skip(page * 100)
                    .take(100)
                    .map(|line| line.display())
                    .collect::<Vec<_>>()
                    .join("\n");
                let contents = caption(&text, 17, [220; 3], body.w - 20.);
                let filter = caption(&query, 17, [220; 3], search.w - 10.);
                cached = Some((key, text, contents, filter));
            }
            let (_, text, contents, filter) = cached.as_ref().unwrap();
            if body.contains(point) {
                scroll = (scroll - mouse_wheel().1 * 36.).clamp(0., (contents.size.y - body.h + 12.).max(0.));
            }
            contents.draw(body.point() + vec2(5., 4.), scroll, body.h - 8., font);
            filter.draw(search.point() + vec2(4., 3.), 0., 26., font);
            dialog::text(font, &format!("{}/{}", page + 1, pages), origin.x + 316., origin.y + 73., 16, dialog::PALE);
            draw_line(slider.x, slider.center().y, slider.right(), slider.center().y, 1., GRAY);
            let thumb = if pages > 1 { page as f32 / (pages - 1) as f32 } else { 0.5 };
            draw_rectangle(slider.x + thumb * (slider.w - 9.), slider.y + 3., 9., 18., DARKGRAY);
            for (r, caption) in [(back, "<"), (next, ">")] {
                draw_rectangle_lines(r.x, r.y, r.w, r.h, 1., dialog::GOLD);
                dialog::text(font, caption, r.x + 7., r.y + 18., 17, dialog::PALE);
            }
            let copy = rect(16., 555., 27., 26.);
            let close = rect(670., 555., 112., 26.);
            for r in [copy, close] {
                let state = if r.contains(point) {
                    title_screen::button_canvas::State::Focused
                } else {
                    title_screen::button_canvas::State::Enabled
                };
                buttons[state as usize].draw(r, state);
            }
            if let Some(icon) = &copy_icon {
                draw_texture(icon, copy.x + 1., copy.y + 1., WHITE);
            }
            if click && copy.contains(point) {
                macroquad::miniquad::window::clipboard_set(text);
            }
            close_label.draw((close.center() - close_label.size / 2.).floor(), 0., close.h, font);
            set_default_camera();
            let dismiss = is_key_pressed(KeyCode::Escape) || click && close.contains(point);
            next_frame().await;
            if dismiss {
                return Ok(());
            }
        }
    }
}

fn edit_line(text: &mut String, replace: &mut bool) -> bool {
    let mut changed = false;
    let ctrl = is_key_down(KeyCode::LeftControl)
        || is_key_down(KeyCode::RightControl)
        || is_key_down(KeyCode::LeftSuper)
        || is_key_down(KeyCode::RightSuper);
    if ctrl && is_key_pressed(KeyCode::A) {
        *replace = true;
    }
    if is_key_pressed(KeyCode::Backspace) {
        if *replace {
            text.clear();
            *replace = false;
        } else {
            text.pop();
        }
        changed = true;
    }
    while let Some(ch) = get_char_pressed() {
        if !ctrl && !ch.is_control() {
            if *replace {
                text.clear();
                *replace = false;
            }
            text.push(ch);
            changed = true;
        }
    }
    changed
}

pub(super) fn label(
    root: &Path,
    locale: &Locale,
    font: Option<&Font>,
    text: &str,
    size: u16,
    color: [u8; 3],
    limit: f32,
) -> Label {
    #[cfg(windows)]
    let renderer = title_screen::tip_pango::Text::load(root, locale.game("Lato"));
    Label::new(
        text,
        false,
        size,
        color,
        limit,
        font,
        #[cfg(windows)]
        renderer.as_ref(),
    )
}

pub(super) fn draw_recent(line: &Label, font: Option<&Font>) {
    draw_rectangle(5., 31., line.size.x + 8., line.size.y + 4., Color::from_rgba(0, 0, 0, 160));
    line.draw(vec2(9., 33.), 0., line.size.y, font);
}

pub(super) async fn read_line(root: &Path, locale: &Locale, font: Option<&Font>, prompt: &str) -> Option<String> {
    let board = dialog::Backdrop::capture(FilterMode::Nearest);
    let prompt = label(root, locale, font, prompt, 15, [255, 255, 0], 280.);
    #[cfg(windows)]
    let renderer = title_screen::tip_pango::Text::load(root, locale.game("Lato"));
    let mut text = String::new();
    let mut replace = false;
    let mut shown = None;
    next_frame().await;
    while get_char_pressed().is_some() {}
    loop {
        set_default_camera();
        draw_texture_ex(
            board.texture(),
            0.,
            0.,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(screen_width(), screen_height())),
                flip_y: true,
                ..Default::default()
            },
        );
        let board = render::board_viewport();
        let left = 11. + prompt.size.x;
        let w = (board.width - left - 12.).max(32.);
        let y = board.y + board.height - 28.;
        draw_rectangle(6., y, prompt.size.x + 3., 22., Color::from_rgba(0, 0, 0, 150));
        draw_rectangle(left, y, w, 22., Color::from_rgba(0, 0, 0, 175));
        prompt.draw(vec2(8., y + 1.), 0., 22., font);
        if edit_line(&mut text, &mut replace) || shown.is_none() {
            shown = Some(Label::new(
                &text,
                false,
                15,
                [240; 3],
                w - 8.,
                font,
                #[cfg(windows)]
                renderer.as_ref(),
            ));
        }
        let value = shown.as_ref().unwrap();
        value.draw(vec2(left + 4., y + 1.), 0., 22., font);
        draw_line(left + 4. + value.size.x, y + 2., left + 4. + value.size.x, y + 19., 1., WHITE);
        let done = is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter);
        let cancel = is_key_pressed(KeyCode::Escape);
        next_frame().await;
        if done || cancel {
            return (!cancel && !text.trim().is_empty()).then_some(text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chat_survives_disk_reload_and_replay_only_shows_messages_sent_by_that_step() {
        let dir = std::env::temp_dir().join(format!("rustnoth-chat-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut log = Log::load(&dir).unwrap();
        log.send(0, 1, "North".into(), "Hold <bridge> & 山".into());
        log.send(2, 2, "South".into(), "Move $ally".into());
        log.save(&dir, 2).unwrap();
        let read = Log::load(&dir).unwrap();
        assert_eq!(read.visible(0, "").len(), 1);
        assert_eq!(read.visible(2, "山")[0].text, "Hold <bridge> & 山");
        assert_eq!(read.visible(2, "south")[0].text, "Move $ally");
        fs::remove_dir_all(dir).unwrap();
    }
}
