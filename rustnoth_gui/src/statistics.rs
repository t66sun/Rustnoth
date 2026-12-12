//! Current-side statistics from the original statistics_dialog.cfg.
mod tooltip;
use crate::{
    BoardData, dialog::{self, Backdrop}, render::{self, BoardArt, Label},
    title_screen::{self, ButtonBacking, button_canvas, locale::Locale},
};
use engine_lite::fixed_match::statistics::{CombatCounts, SideStatistics};
use macroquad::prelude::*;
use std::{error::Error, path::Path};

const GOLD: [u8; 3] = [186, 172, 125];
const TEXT: [u8; 3] = [215; 3];

fn actual_and_expected(actual: i64, hundredths: i64) -> String {
    if hundredths == 0 { return "+0% (0 + 0)".into(); }
    let expected = hundredths as f64 / 100.;
    let difference = actual as f64 - expected;
    let sign = if difference < 0. { "−" } else { "+" };
    format!("{:+.0}% ({expected} {sign} {:.0})", (difference * 100. / expected).round(), difference.abs().round())
}

fn probability(percentile: f64) -> String {
    if percentile > 0.9995 { "100".into() } else { format!("{:.1}", percentile * 100.) }
}

fn hit_result(counts: &CombatCounts) -> (String, String) {
    let hits: u32 = counts.chances.values().map(|(_, h)| h).sum();
    let expected = counts.chances.iter().map(|(&p, &(n, _))| i64::from(p) * i64::from(n)).sum();
    let result = actual_and_expected(i64::from(hits), expected);
    if counts.chances.is_empty() { return (result, "—".into()); }
    // The native percentile is P(fewer hits) + 0.5 * P(exactly this many).
    let mut dist = vec![0.; hits as usize + 1];
    dist[0] = 1.;
    for (&chance, &(strikes, _)) in &counts.chances {
        let p = f64::from(chance) / 100.;
        for _ in 0..strikes {
            for k in (1..dist.len()).rev() { dist[k] = dist[k] * (1.-p) + dist[k-1] * p; }
            dist[0] *= 1.-p;
        }
    }
    let percentile = dist[..hits as usize].iter().sum::<f64>() + 0.5 * dist[hits as usize];
    (result, probability(percentile))
}

fn row(rect: Rect, selected: bool, selection: Option<&Texture2D>) {
    draw_rectangle(rect.x,rect.y,rect.w,rect.h,Color::from_rgba(0,0,0,89));
    if selected {
        if let Some(texture) = selection {
            draw_texture_ex(texture,rect.x,rect.y,WHITE,DrawTextureParams { dest_size: Some(rect.size()), ..Default::default() });
        }
        draw_rectangle_lines(rect.x+0.5,rect.y+0.5,rect.w-1.,rect.h-1.,1.,Color::from_rgba(185,158,75,255));
    }
}

pub(super) async fn show<'a>(data: &'a BoardData, current: &'a SideStatistics, side: usize,
    mut levels: Vec<(&'a str, &'a SideStatistics)>,
    locale: &mut Locale, art: &BoardArt) -> Result<(), Box<dyn Error>> {
    let root = &data.wesnoth_root;
    let font = art.font.as_ref();
    #[cfg(windows)]
    let renderer = title_screen::tip_pango::Text::load(root, locale.game("Lato"));
    let label = |s: &str, size, color| Label::new(s, false, size, color, 520., font,
        #[cfg(windows)] renderer.as_ref());
    let side_name = data.turn_names.get(side-1).map(String::as_str).unwrap_or("");
    let mut heading = locale.ui("Statistics").to_owned();
    if !side_name.is_empty() { heading.push_str(&format!(" ({side_name})")); }
    let heading = label(&heading, 22, GOLD);
    levels.push((&data.title, current));
    let total = SideStatistics::total(levels.iter().map(|&(_, stats)| stats));
    let scenario: Vec<_> = std::iter::once(label(locale.ui("All Scenarios"),15,GOLD))
        .chain(levels.iter().map(|(name,_)| label(name,15,GOLD))).collect();
    let close = label(locale.ui("Close"),16,GOLD);
    let capture = Backdrop::capture(FilterMode::Nearest);
    let mut period = levels.len();
    let mut cursor = [0usize; 3];
    let mut group = 0;
    let background = render::load_texture(&root.join("images/dialogs/opaque-background.png"),None);
    let selected = render::load_texture(&root.join("images/dialogs/selection-background.png"),None);
    let gold = data.assets.resolve_image(Path::new("themes/gold.png")).and_then(|p| render::load_texture(&p,None));
    let dropdown_art = ["button_dropdown.png","button_dropdown-pressed.png"].map(|name|
        render::load_texture(&root.join("images/buttons/button_dropdown").join(name),None));
    let arrows = ["short_arrow_ornate_left_25.png","short_arrow_ornate_left_25-active.png","short_arrow_ornate_left_25-pressed.png"]
        .map(|name| render::load_texture(&root.join("images/icons/arrows").join(name),None));
    let buttons = ButtonBacking::load(root)?;
    'selection: loop {
    let stats = if period == 0 { &total } else { levels[period-1].1 };
    let this_turn = period == levels.len();
    let kinds = [&stats.recruits, &stats.recalls, &stats.advancements, &stats.losses, &stats.kills];
    let names = ["stats^Recruits", "Recalls", "Advancements", "Losses", "Kills"]
        .map(|s| label(locale.ui(s).trim_start_matches("stats^"),17,TEXT));
    let numbers = kinds.map(|s| label(&s.kinds.values().sum::<u32>().to_string(),15,TEXT));
    let costs = std::array::from_fn::<_,5,_>(|i| label(&if i == 2 { "—".into() } else { kinds[i].value.to_string() },15,TEXT));
    let details = kinds.map(|s| s.kinds.iter().map(|(id,n)| {
        let unit = data.assets.unit_help_text(id)
            .map_or_else(|| id.to_owned(), |node| locale.attribute(root, node, "name", id));
        let name = locale.ui("$count|× $name").replace("$count|", &n.to_string()).replace("$name", &unit);
        let texture = data.assets.unit_image(id).and_then(|p| render::load_texture(&p,art.team_colors.as_ref().map(|pal|(pal,side))));
        (label(&name,17,TEXT), texture)
    }).collect::<Vec<_>>());
    let headers = ["Damage","Hits","Overall","This Turn"].map(|s| label(locale.ui(s),15,GOLD));
    let directions = ["Inflicted","Taken"].map(|s| label(locale.ui(s),17,TEXT));
    let config = std::fs::read_to_string(root.join("data/game_config.cfg")).unwrap_or_default();
    let palette: Vec<_> = config.lines().filter_map(|line| line.split_once('='))
        .find(|(key,_)| key.trim() == "red_green_scale_text").into_iter()
        .flat_map(|(_,value)| value.trim().trim_matches('"').split(','))
        .filter_map(|hex| u32::from_str_radix(hex.trim(),16).ok())
        .map(|rgb| [(rgb>>16) as u8,(rgb>>8) as u8,rgb as u8]).collect();
    let combat = [&stats.overall, &stats.turn].map(|period| std::array::from_fn::<_,2,_>(|direction| {
        let s = &period[direction];
        let (hits, score) = hit_result(s);
        let color = score.parse::<f64>().ok().and_then(|percent| {
            let fraction = if direction == 0 { percent } else { 100.-percent } / 100.;
            palette.get((fraction * palette.len().saturating_sub(1) as f64).round() as usize)
        }).copied().unwrap_or(TEXT);
        [label(&actual_and_expected(s.damage,(s.expected_damage+5)/10*10),15,TEXT),
            label(&hits,15,TEXT), label(&score,15,color)]
    }));
    let mut choosing = false;
    let mut highlighted = period;
    let mut first = period.saturating_sub(11);
    let mut detail_first = 0usize;
    let mut tooltip = tooltip::Hover::default();
    let first_col = names.iter().map(|l| l.size.x+10.).fold(118.,f32::max);
    let stat_col = combat.iter().flatten().map(|cells| cells[0].size.x.max(cells[1].size.x+cells[2].size.x+15.)+10.).fold(127.,f32::max);
    let list_width = first_col + 2.*stat_col - 4.;
    let heading_width = heading.size.x + scenario.iter().map(|l| l.size.x).fold(150.,f32::max) + 68.;
    next_frame().await;
    loop {
        let detail = &details[cursor[0]];
        let extra = detail.iter().map(|(name,_)| name.size.x+83.).fold(0.,f32::max);
        let width = (list_width+42.+extra).max(heading_width);
        let screen = vec2(screen_width(),screen_height());
        set_default_camera();
        draw_texture_ex(capture.texture(),0.,0.,WHITE,DrawTextureParams {dest_size:Some(screen),flip_y:true,..Default::default()});
        let scale = (screen.x/(width+6.)).min(screen.y/462.).clamp(0.01,1.);
        let canvas = screen/scale;
        set_camera(&dialog::setup_camera(canvas.x,canvas.y));
        let pos = ((canvas-vec2(width,456.))/2.).floor();
        let rect = |x,y,w,h| Rect::new(pos.x+x,pos.y+y,w,h);
        let mouse = Vec2::from(mouse_position())/scale;
        let click = is_mouse_button_released(MouseButton::Left);
        let draw = |l:&Label, x, cy| l.draw((pos+vec2(x,cy-l.size.y/2.)).floor(),0.,l.size.y+1.,font);
        let button = |r:Rect| {
            let state = if r.contains(mouse) { if is_mouse_button_down(MouseButton::Left) { button_canvas::State::Pressed } else { button_canvas::State::Focused } } else { button_canvas::State::Enabled };
            buttons[state as usize].draw(r,state);
        };
        draw_rectangle(pos.x,pos.y,width,456.,Color::from_rgba(16,22,35,255));
        if let Some(bg) = &background { title_screen::tiled(rect(2.,2.,width-4.,452.),bg); }
        draw_rectangle_lines(pos.x+1.,pos.y+1.,width-2.,454.,1.,Color::from_rgba(114,79,46,255));
        draw(&heading,15.,30.);
        let scenario_width = scenario.iter().map(|l| l.size.x).fold(150.,f32::max)+30.;
        let scenario_x = width-18.-scenario_width;
        let dropdown = rect(scenario_x,14.,scenario_width,30.);
        let hovered = dropdown.contains(mouse);
        let pressed = hovered && is_mouse_button_down(MouseButton::Left);
        let state = if pressed { button_canvas::State::Pressed } else if hovered { button_canvas::State::Focused } else { button_canvas::State::Enabled };
        if let Some(bg) = &dropdown_art[usize::from(hovered && !pressed)] { button_canvas::draw(dropdown,bg,state); }
        draw(&scenario[period],scenario_x+7.,29.);
        if let Some(arrow) = &arrows[usize::from(hovered)+usize::from(pressed)] {
            draw_texture_ex(arrow,dropdown.right()-25.,dropdown.y+2.,WHITE,DrawTextureParams {
                dest_size:Some(vec2(25.,25.)), rotation:-std::f32::consts::FRAC_PI_2, ..Default::default()
            });
        }
        let pick = click && !choosing;
        for i in 0..5 {
            let y=54.+31.*i as f32;
            let r=rect(15.,y,list_width,31.);
            row(r,cursor[0]==i,selected.as_ref());
            draw(&names[i],20.,y+15.5);
            draw(&numbers[i],20.+first_col,y+15.5);
            if let Some(im) = &gold {
                draw_texture(im,pos.x+first_col+stat_col-5.,pos.y+y+(31.-im.height())/2.,WHITE);
            }
            draw(&costs[i],20.+first_col+stat_col,y+15.5);
            if pick && r.contains(mouse) { cursor[0]=i; group=0; detail_first=0; }
        }
        let detail_rect=rect(list_width+20.,54.,extra,155.);
        if !choosing && detail_rect.contains(mouse) {
            let wheel=mouse_wheel().1;
            if wheel<0. { detail_first=(detail_first+1).min(detail.len().saturating_sub(2)); }
            if wheel>0. { detail_first=detail_first.saturating_sub(1); }
        }
        for (j,(name,image)) in detail.iter().skip(detail_first).take(2).enumerate() {
            let y=54.+j as f32*75.;
            row(rect(list_width+20.,y,extra,75.),j==0,selected.as_ref());
            if let Some(im)=image { draw_texture_ex(im,pos.x+list_width+21.,pos.y+y,WHITE,DrawTextureParams {dest_size:Some(vec2(72.,72.)),..Default::default()}); }
            draw(name,list_width+95.,y+38.);
        }
        let mut cell = None;
        for section in 0..2 {
            let y=233.+97.*section as f32;
            draw(&headers[section],20.,y);
            draw(&headers[2],20.+first_col,y);
            if this_turn { draw(&headers[3],20.+first_col+stat_col,y); }
            for direction in 0..2 {
                let top=y+15.+29.*direction as f32;
                let r=rect(15.,top,list_width,29.);
                row(r,cursor[section+1]==direction,selected.as_ref());
                draw(&directions[direction],20.,top+14.5);
                for (time,table) in combat.iter().take(1 + usize::from(this_turn)).enumerate() {
                    let x=22.+first_col+time as f32*stat_col;
                    draw(&table[direction][section],x,top+14.5);
                    let score = &table[direction][2];
                    let bounds = rect(x, top + 5., stat_col - 10., 19.);
                    if section == 1 { draw(score, x + bounds.w - score.size.x, top + 14.5); }
                    if !choosing && bounds.contains(mouse) {
                        cell = tooltip::Cell::at(section, time, direction, bounds.right() - mouse.x, score.size.x);
                    }
                }
                if pick && r.contains(mouse) { cursor[section+1]=direction; group=section+1; }
            }
        }
        let close_rect=rect(width-129.,413.,111.,26.);
        button(close_rect);
        draw(&close,width-73.-close.size.x/2.,426.);
        if choosing {
            let wheel = mouse_wheel().1;
            if is_key_pressed(KeyCode::Up) || wheel > 0. { highlighted = highlighted.saturating_sub(1); }
            if is_key_pressed(KeyCode::Down) || wheel < 0. { highlighted = (highlighted+1).min(levels.len()); }
            first = first.clamp(highlighted.saturating_sub(11), highlighted);
            let mut choice = is_key_pressed(KeyCode::Enter).then_some(highlighted);
            for (i,s) in scenario.iter().enumerate().skip(first).take(12) {
                let y = 44. + (i-first) as f32*28.;
                let r=rect(scenario_x,y,scenario_width,28.);
                draw_rectangle(r.x,r.y,r.w,r.h,Color::from_rgba(15,21,31,255));
                row(r,i==highlighted,selected.as_ref());
                draw(s,scenario_x+7.,y+14.);
                if click && r.contains(mouse) { choice=Some(i); }
            }
            if let Some(index) = choice {
                period = index;
                set_default_camera();
                continue 'selection;
            }
            if click || is_key_pressed(KeyCode::Escape) { choosing=false; }
        } else if click && dropdown.contains(mouse) {
            highlighted = period;
            choosing = true;
        }
        else {
            if is_key_pressed(KeyCode::Escape) || is_key_pressed(KeyCode::Enter) || click && close_rect.contains(mouse) {
                set_default_camera();
                return Ok(());
            }
            if is_key_pressed(KeyCode::Down) { cursor[group]=(cursor[group]+1).min(if group==0 {4} else {1}); detail_first=0; }
            if is_key_pressed(KeyCode::Up) { cursor[group]=cursor[group].saturating_sub(1); detail_first=0; }
        }
        tooltip.draw(cell, mouse, canvas, font, |cell, width| {
            Label::new(&cell.text(stats, locale), true, 15, TEXT, width, font,
                #[cfg(windows)] renderer.as_ref())
        });
        set_default_camera();
        next_frame().await;
    }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn statistics_match_the_native_zero_and_mixed_hit_columns() {
        let mut counts = CombatCounts::default();
        assert_eq!(hit_result(&counts), ("+0% (0 + 0)".into(),"—".into()));
        counts.chances.insert(50,(2,2));
        assert_eq!(hit_result(&counts), ("+100% (1 + 1)".into(),"87.5".into()));
        counts.chances.insert(100,(1,1));
        assert_eq!(hit_result(&counts), ("+50% (2 + 1)".into(),"87.5".into()));
        assert_eq!(actual_and_expected(2,320), "-38% (3.2 − 1)");
    }
}
