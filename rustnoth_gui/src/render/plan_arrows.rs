//! Arrow pieces from images/arrows follow the enter and exit directions at each hex.
use super::{BoardLayout, TeamColors, Viewport, draw_centered, load_texture};
use engine_lite::{fixed_match::move_preview::MovePreview, hex::{Direction, Hex}};
use macroquad::prelude::*;
use std::{collections::HashMap, path::{Path, PathBuf}};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Edge { End, Teleport, Neighbor(usize) }

impl Edge {
    fn from(at: Hex, other: Option<&(Hex, u32)>) -> Self {
        let Some((other, _)) = other else { return Self::End };
        at.direction_to_neighbor(*other).map_or(Self::Teleport, |d| {
            Self::Neighbor(Direction::CLOCKWISE.iter().position(|dir| *dir == d).unwrap())
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Piece { enter: Edge, exit: Edge, pre_end: bool }

impl Piece {
    fn file(self) -> String {
        let dirs = ["n","ne","se","s","sw","nw"];
        let ending = if self.pre_end { "_ending" } else { "" };
        match (self.enter, self.exit) {
            (Edge::Neighbor(a), Edge::Teleport) => format!("teleport-out-{}", dirs[a]),
            (_, Edge::Teleport) => "teleport-out".into(),
            (Edge::Teleport, Edge::Neighbor(b)) => format!("teleport-in-{}", dirs[b]),
            (Edge::Teleport, _) => "teleport-in".into(),
            (Edge::End, Edge::Neighbor(b)) => format!("start-{}{ending}", dirs[b]),
            (Edge::Neighbor(a), Edge::End) => format!("end-{}", dirs[a]),
            (Edge::Neighbor(a), Edge::Neighbor(b)) if a < b => format!("{}-{}{ending}", dirs[a], dirs[b]),
            (Edge::Neighbor(a), Edge::Neighbor(b)) => format!("{}{ending}-{}", dirs[b], dirs[a]),
            (Edge::End, Edge::End) => unreachable!("a move includes two hexes"),
        }
    }
}

pub(super) struct Art {
    root: PathBuf,
    textures: HashMap<(Piece, usize, bool), Option<Texture2D>>,
    notice: Vec<super::Label>,
    expires: f64,
}

impl Art {
    pub fn new(root: &Path) -> Self {
        Self { root: root.join("images/arrows"), textures: HashMap::new(), notice: Vec::new(), expires: 0. }
    }

    pub fn draw(&mut self, route: &MovePreview, layout: &BoardLayout, viewport: Viewport, side: usize,
        palette: Option<&TeamColors>, focus: bool) {
        for steps in route.legs().filter(|leg| leg.len() > 1) {
            self.draw_leg(steps, layout, viewport, side, palette, focus);
        }
    }

    fn draw_leg(&mut self, steps: &[(Hex, u32)], layout: &BoardLayout, viewport: Viewport, side: usize,
        palette: Option<&TeamColors>, focus: bool) {
        let size = layout.tile_size();
        for (i, &(at, _)) in steps.iter().enumerate() {
            let [x,y] = layout.tile_origin(at);
            if !super::visible_rect(viewport, vec2(x,y), Vec2::splat(size)) { continue; }
            let piece = Piece {
                enter: Edge::from(at, i.checked_sub(1).and_then(|j| steps.get(j))),
                exit: Edge::from(at, steps.get(i+1)),
                pre_end: i+2 == steps.len(),
            };
            let texture = self.textures.entry((piece,side,focus)).or_insert_with(|| {
                let style = if focus { "focus" } else { "standard" };
                load_texture(&self.root.join(style).join(format!("{}.png", piece.file())), palette.map(|p| (p,side)))
            });
            if let Some(texture) = texture {
                draw_centered(texture, vec2(x+size/2.,y+size/2.), size, Some(viewport));
            }
        }
    }
}

// whiteboard/move.cpp uses the lower center of each future destination hex.
pub(super) fn draw_turns(route: &MovePreview, layout: &BoardLayout, viewport: Viewport, font: Option<&Font>) {
    let size = layout.tile_size();
    let font_size = (17. * size / super::ART_HEX_SIZE).round().max(1.) as u16;
    for (index, &end) in route.turn_ends.iter().enumerate().skip(1) {
        let [x, y] = layout.tile_origin(route.steps[end].0);
        let center = vec2(x + size * 0.5, y + size * 0.8);
        if !viewport.contains(center.to_array()) { continue; }
        let label = (index + 1).to_string();
        let text = measure_text(&label, font, font_size, 1.);
        let left = center.x - text.width / 2.;
        let baseline = center.y + text.offset_y - text.height / 2.;
        for (dx, dy, color) in [(-1., 0., BLACK), (1., 0., BLACK), (0., -1., BLACK), (0., 1., BLACK),
            (0., 0., Color::from_rgba(221, 221, 221, 255))]
        {
            draw_text_ex(&label, left + dx, baseline + dy, TextParams { font, font_size, color, ..Default::default() });
        }
    }
}

impl super::BoardArt {
    pub(crate) fn announce_planning(&mut self, active: bool, _root: &Path, locale: &crate::title_screen::locale::Locale) {
        let mut lines = vec![locale.game(if active { "Planning mode activated!" } else { "Planning mode deactivated!" }).to_owned()];
        if active { lines.push(locale.game("(press $hotkey to deactivate)").replace("$hotkey", "p")); }
        #[cfg(windows)]
        let renderer = crate::title_screen::tip_pango::Text::load(_root, locale.game("Lato"));
        self.plan_arrows.notice = lines.iter().map(|text| {
            super::Label::new(text, false, 24, [221; 3], super::board_viewport().width, self.font.as_ref(),
                #[cfg(windows)] renderer.as_ref())
        }).collect();
        self.plan_arrows.expires = get_time() + 1.6;
    }

    pub(crate) fn draw_planning_notice(&self) {
        if get_time() >= self.plan_arrows.expires { return; }
        let map = super::board_viewport();
        let mut y = map.y + (map.height / 3.).floor();
        for label in &self.plan_arrows.notice {
            label.draw(vec2(map.x + ((map.width-label.size.x)/2.).floor(), y), 0., label.size.y, self.font.as_ref());
            y += label.size.y;
        }
    }
}
