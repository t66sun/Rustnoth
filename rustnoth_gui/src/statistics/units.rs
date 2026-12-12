//! The optional selection in statistics_dialog.cfg's stats_list_units.
use super::{Label, row, title_screen};
use crate::list_scroll::Scroll;
use macroquad::prelude::*;

const HEIGHT: f32 = 75.;

#[derive(Default)]
pub(super) struct List {
    scroll: Scroll,
    selected: Option<usize>,
}

impl List {
    fn click(&mut self, y: f32, count: usize) {
        let index = ((y + self.scroll.offset) / HEIGHT) as usize;
        if index < count {
            self.selected = (self.selected != Some(index)).then_some(index);
        }
    }

    fn step(&mut self, down: bool, count: usize, height: f32) {
        let index = match self.selected {
            None => 0,
            Some(i) if down => (i + 1).min(count - 1),
            Some(i) => i.saturating_sub(1),
        };
        self.selected = Some(index);
        self.scroll.reveal(index as f32 * HEIGHT, HEIGHT, height);
    }

    pub(super) fn draw(&mut self, rows: &[(Label, Option<Texture2D>)], rect: Rect,
        bar: &title_screen::ListScrollbar, selection: Option<&Texture2D>, font: Option<&Font>,
        scale: f32, mouse: Vec2, focused: bool) {
        let total = rows.len() as f32 * HEIGHT;
        bar.update(&mut self.scroll, rect, total, mouse, mouse_wheel().1, scale);
        let area = Rect { w: rect.w - if total > rect.h { 15. } else { 0. }, ..rect };
        if area.contains(mouse) && is_mouse_button_pressed(MouseButton::Left) {
            self.click(mouse.y - area.y, rows.len());
        }
        let down = is_key_pressed(KeyCode::Down);
        if focused && (down || is_key_pressed(KeyCode::Up)) {
            self.step(down, rows.len(), area.h);
        }
        title_screen::clip_list(Some(area), scale);
        for (i, (label, sprite)) in rows.iter().enumerate() {
            let y = area.y + i as f32 * HEIGHT - self.scroll.offset;
            if y + HEIGHT <= area.y || y >= area.bottom() { continue; }
            row(Rect::new(area.x, y, area.w, HEIGHT), self.selected == Some(i), selection);
            if let Some(image) = sprite {
                draw_texture_ex(image, area.x+1., y, WHITE,
                    DrawTextureParams { dest_size: Some(vec2(72., 72.)), ..Default::default() });
            }
            label.draw(vec2(area.x + 75., y + (HEIGHT - label.size.y) / 2.).floor(),
                0., label.size.y + 1., font);
        }
        title_screen::clip_list(None, scale);
    }
}

#[test]
fn unit_selection_follows_the_scrolled_row_and_can_be_cleared() {
    let mut list = List::default();
    assert_eq!(list.selected, None);
    list.click(99., 4);
    assert_eq!(list.selected, Some(1));
    list.step(true, 4, 155.);
    assert_eq!((list.selected, list.scroll.offset), (Some(2), 70.));
    list.click(99., 4);
    assert_eq!(list.selected, None);
    list.step(false, 4, 155.);
    assert_eq!((list.selected, list.scroll.offset), (Some(0), 0.));
}
