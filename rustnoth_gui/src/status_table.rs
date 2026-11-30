//! The two pages of the original game_stats.cfg dialog.
use crate::{
    BoardData, dialog::{self, Backdrop}, render::{self, BoardArt, Label},
    title_screen::{self, ButtonBacking, button_canvas, locale::Locale},
};
use engine_lite::{fixed_match::status_table::SideStatus, hex::Hex, observation::Observation, scenario_sides::SideController};
use macroquad::prelude::*;
use rustnoth_gui::session::{Players, Session};
use std::{cmp::Ordering, error::Error};

const HEADERS: [&[&str]; 2] = [
    &["Leader", "Team", "Gold", "Villages", "Units", "Upkeep", "Income"],
    &["Leader", "Side", "Starting\nGold", "Base\nIncome", "Gold Per\nVillage", "Support Per\nVillage", "Fog", "Shroud"],
];
const TEXT: [u8; 3] = [215; 3];
const GOLD: [u8; 3] = [186, 172, 125];
const ROW: f32 = 82.;

struct Cell {
    value: String,
    label: Label,
}

struct Row {
    side: usize,
    leader: Option<Hex>,
    image: Option<Texture2D>,
    name: Cell,
    controller: Label,
    pages: [Vec<Cell>; 2],
}

fn values(status: &SideStatus, locale: &Locale) -> [Vec<String>; 2] {
    let mut current = vec![status.team.clone()];
    if let Some(e) = &status.economy {
        let villages = e.map_villages.map_or_else(|| e.villages.to_string(), |all| format!("{}/{all}", e.villages));
        current.extend([e.gold.to_string(), villages, e.units.to_string(), e.upkeep.to_string(), format!("{:+}", e.income)]);
    } else {
        current.resize(6, String::new());
    }
    let yes_no = |value| locale.ui(if value { "yes" } else { "no" }).to_owned();
    let settings = vec![status.side.to_string(), status.starting_gold.to_string(), status.base_income.to_string(),
        status.village_gold.to_string(), status.village_support.to_string(), yes_no(status.fog), yes_no(status.shroud)];
    [current, settings]
}

impl Row {
    fn compare(&self, other: &Self, page: usize, col: usize) -> Ordering {
        if col == 0 { return self.name.value.cmp(&other.name.value); }
        let a = &self.pages[page][col-1].value;
        let b = &other.pages[page][col-1].value;
        if page == 0 && col >= 2 || page == 1 && (1..=5).contains(&col) {
            let number = |text: &str| text.split('/').next()?.parse::<i64>().ok();
            number(a).cmp(&number(b))
        } else { a.cmp(b) }
    }
}

fn centered(label: &Label, rect: Rect, font: Option<&Font>) {
    label.draw((rect.center() - label.size / 2.).floor(), 0., rect.h, font);
}

pub(super) async fn show(data: &BoardData, session: &Session<'_>, view: &Observation, players: Players,
    locale: &Locale, art: &BoardArt) -> Result<Option<Hex>, Box<dyn Error>> {
    let root = &data.wesnoth_root;
    let font = art.font.as_ref();
    #[cfg(windows)]
    let renderer = title_screen::tip_pango::Text::load(root, locale.game("Lato"));
    let label = |value: &str, size, color, width| Label::new(value, false, size, color, width, font,
        #[cfg(windows)] renderer.as_ref());
    let mut rows: Vec<_> = session.side_status().iter().map(|s| {
        let leader = view.units.iter().find(|u| u.side == s.side && u.can_recruit);
        let name = if players != Players::Campaign && (leader.is_some() || s.economy.is_none()) {
            data.turn_names.get(s.side-1).cloned().unwrap_or_default()
        } else if let Some(u) = leader {
            session.unit_report(u.position, u.position).and_then(|r| r.name).unwrap_or_default()
        } else if s.economy.is_none() { locale.ui("Unknown").into() } else { String::new() };
        let palette = art.team_colors.as_ref();
        let color = palette.and_then(|p| p.marker_color(s.side)).unwrap_or(TEXT);
        let controller = match s.controller {
            SideController::Ai => "controller^AI", SideController::Human => "controller^Human",
            SideController::Reserved => "controller^Reserved", SideController::Empty => "controller^Idle",
        };
        let controller = locale.ui(controller).trim_start_matches("controller^");
        let image_path = match leader {
            Some(u) => data.assets.unit_image(&u.type_id),
            None if s.economy.is_none() => data.assets.resolve_image(std::path::Path::new("units/unknown-unit.png")),
            _ => None,
        };
        let pages = values(s, locale).map(|cells| cells.into_iter().map(|value| {
            let color = if value.parse::<i64>().is_ok_and(|n| n < 0) { [255,0,0] } else { TEXT };
            Cell { label: label(&value, 15, color, 180.), value }
        }).collect());
        Row { side: s.side, leader: leader.map(|u| u.position),
            image: image_path.and_then(|p| render::load_texture(&p, palette.map(|p| (p,s.side)))),
            name: Cell { label: label(&name, 17, color, 200.), value: name },
            controller: label(controller, 14, [128;3], 160.), pages }
    }).collect();
    let titles = ["Current Status","Scenario Settings"].map(|s| label(locale.ui(s), 22, GOLD, 500.));
    let headings = HEADERS.map(|keys| keys.iter().map(|key| label(locale.ui(key), 15, GOLD, 150.)).collect::<Vec<_>>());
    let tabs = ["Game Stats","Scenario Settings"].map(|s| label(locale.ui(s), 17, TEXT, 300.));
    let buttons = ["Scroll To","Close"].map(|s| label(locale.ui(s), 16, GOLD, 220.));
    let widths = [0, 1].map(|page| {
        headings[page].iter().enumerate().map(|(col, head)| {
            let content = rows.iter().map(|r| {
                if col == 0 { 72. + r.name.label.size.x.max(r.controller.size.x) }
                else { r.pages[page][col-1].label.size.x }
            }).fold(0., f32::max);
            10. + content.max(head.size.x)
        }).collect::<Vec<_>>()
    });
    let list_w = widths.iter().map(|cols| cols.iter().sum::<f32>()).fold(536., f32::max);
    let tab_w = (tabs.iter().map(|t| t.size.x).fold(0., f32::max) + 24.).max(176.);
    let window_w = (list_w + 32.).max(2. * tab_w + 32.);
    let image = |name| render::load_texture(&root.join("images/dialogs").join(name), None);
    let background = image("opaque-background.png");
    let selected = image("selection-background.png");
    let button_art = ButtonBacking::load(root)?;
    let board = Backdrop::capture(FilterMode::Nearest);
    let mut cursor = 0usize;
    let mut first = 0;
    let mut page = 0usize;
    let mut sort = None;
    let mut previous = None;
    next_frame().await;
    loop {
        set_default_camera();
        let screen = vec2(screen_width(), screen_height());
        draw_texture_ex(board.texture(),0.,0.,WHITE,DrawTextureParams { dest_size: Some(screen), flip_y: true, ..Default::default() });
        let scale = (screen.x / (window_w+8.)).min(screen.y / 290.).min(1.).max(0.01);
        let canvas = screen / scale;
        set_camera(&dialog::setup_camera(canvas.x, canvas.y));
        let count = rows.len().min(((canvas.y.min(750.) - 200.) / ROW).floor().max(1.) as usize);
        let size = vec2(window_w, 200. + count as f32 * ROW);
        let pos = ((canvas - size) / 2.).floor();
        let rect = Rect::new(pos.x, pos.y, size.x, size.y);
        draw_rectangle(rect.x,rect.y,rect.w,rect.h,Color::from_rgba(16,22,35,255));
        if let Some(bg) = &background { title_screen::tiled(Rect::new(pos.x+2.,pos.y+2.,size.x-4.,size.y-4.),bg); }
        draw_rectangle_lines(rect.x+1.,rect.y+1.,rect.w-2.,rect.h-2.,1.,Color::from_rgba(114,79,46,255));
        titles[page].draw(pos+vec2(15.,15.),0.,35.,font);
        let mouse = Vec2::from(mouse_position()) / scale;
        let click = is_mouse_button_released(MouseButton::Left);
        let list = Rect::new(pos.x+15.,pos.y+95.,list_w,count as f32 * ROW);
        let mut x = list.x;
        let extra = (list_w - widths[page].iter().sum::<f32>()) / widths[page].len() as f32;
        for (col, heading) in headings[page].iter().enumerate() {
            let w = widths[page][col] + extra;
            let r = Rect::new(x, list.y - 45., w, 45.);
            heading.draw(vec2(x+5.,r.y+1.),0.,43.,font);
            if click && r.contains(mouse) {
                let side = rows.get(cursor).map(|r| r.side);
                let desc = sort == Some((page,col,false));
                rows.sort_by(|a,b| if desc { b.compare(a,page,col) } else { a.compare(b,page,col) });
                sort = Some((page,col,desc));
                cursor = rows.iter().position(|r| Some(r.side)==side).unwrap_or(0);
            }
            x += w;
        }
        let wheel = if list.contains(mouse) { mouse_wheel().1 } else { 0. };
        if is_key_pressed(KeyCode::Down) || wheel < 0. { cursor = (cursor+1).min(rows.len().saturating_sub(1)); }
        if is_key_pressed(KeyCode::Up) || wheel > 0. { cursor = cursor.saturating_sub(1); }
        first = first.min(cursor).max((cursor+1).saturating_sub(count)).min(rows.len().saturating_sub(count));
        let mut confirm = is_key_pressed(KeyCode::Enter);
        for (j, row) in rows.iter().enumerate().skip(first).take(count) {
            let r = Rect::new(list.x,list.y+(j-first) as f32*ROW,list.w,ROW);
            if click && r.contains(mouse) {
                let now = get_time();
                confirm |= previous.is_some_and(|(side,t)| side==row.side && now-t<0.4);
                previous = Some((row.side,now));
                cursor = j;
            }
            draw_rectangle(r.x,r.y,r.w,r.h,Color::from_rgba(0,0,0,89));
            if j == cursor {
                if let Some(bg) = &selected { draw_texture_ex(bg,r.x,r.y,WHITE,DrawTextureParams{ dest_size: Some(r.size()), ..Default::default() }); }
                draw_rectangle_lines(r.x+0.5,r.y+0.5,r.w-1.,r.h-1.,1.,Color::from_rgba(185,158,75,255));
            }
            if let Some(im) = &row.image {
                let size = im.size() * (72./im.width().max(im.height())).min(1.);
                let center = vec2(r.x+41.,r.center().y);
                draw_texture_ex(im,(center.x-size.x/2.).floor(),(center.y-size.y/2.).floor(),WHITE,DrawTextureParams{dest_size:Some(size),..Default::default()});
            }
            let x = r.x+77.;
            row.name.label.draw(vec2(x,r.center().y-row.name.label.size.y),0.,ROW/2.,font);
            row.controller.draw(vec2(x,r.center().y+1.),0.,ROW/2.,font);
            let mut x = r.x + widths[page][0] + extra;
            for (cell,w) in row.pages[page].iter().zip(&widths[page][1..]) {
                cell.label.draw(vec2(x+5.,(r.center().y-cell.label.size.y/2.).floor()),0.,ROW-10.,font);
                x += w + extra;
            }
        }
        for (i, tab) in tabs.iter().enumerate() {
            let r=Rect::new(rect.center().x+(i as f32-1.)*tab_w,list.bottom()+10.,tab_w,31.);
            draw_rectangle(r.x,r.y,r.w,r.h,Color::from_rgba(0,0,0,89));
            if page==i {
                if let Some(bg) = &selected { draw_texture_ex(bg,r.x,r.y,WHITE,DrawTextureParams{dest_size:Some(r.size()),..Default::default()}); }
                draw_rectangle_lines(r.x+0.5,r.y+0.5,r.w-1.,r.h-1.,1.,Color::from_rgba(185,158,75,255));
            }
            centered(tab,r,font);
            if click && r.contains(mouse) { page=i; }
        }
        if is_key_pressed(KeyCode::Left) || is_key_pressed(KeyCode::Right) { page=1-page; }
        let button_w = (buttons.iter().map(|b| b.size.x).fold(0., f32::max)+20.).max(112.);
        for (i, button) in buttons.iter().enumerate() {
            let x = rect.right()-17.-button_w-(1-i) as f32*(button_w+10.);
            let r = Rect::new(x,rect.bottom()-43.,button_w,26.);
            let state = if r.contains(mouse) {
                if is_mouse_button_down(MouseButton::Left) { button_canvas::State::Pressed } else { button_canvas::State::Focused }
            } else { button_canvas::State::Enabled };
            button_art[state as usize].draw(r,state);
            centered(button,r,font);
            if click && r.contains(mouse) { if i==1 { set_default_camera(); return Ok(None); } confirm=true; }
        }
        set_default_camera();
        if is_key_pressed(KeyCode::Escape) { return Ok(None); }
        if confirm { return Ok(rows.get(cursor).and_then(|r| r.leader)); }
        next_frame().await;
    }
}
