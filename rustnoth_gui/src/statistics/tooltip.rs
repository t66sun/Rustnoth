//! Cell tooltips from statistics_dialog.cfg and statistics_dialog::add_hits_row.
use super::{Label, Locale, SideStatistics, probability};
use macroquad::prelude::*;
use std::fmt::Write;

const DAMAGE: &str = "stats dialog^Difference of actual outcome to expected outcome, as a percentage.
The first number in parentheses is the expected number of hitpoints inflicted/taken.
The sum (or difference) of the two numbers in parentheses is the actual number of hitpoints inflicted/taken.";
const HITS: &str = "stats dialog^Difference of actual outcome to expected outcome, as a percentage.
The first number in parentheses is the expected number of hits inflicted/taken.
The sum (or difference) of the two numbers in parentheses is the actual number of hits inflicted/taken.";
const PERCENTILE: &str = "stats dialog^The <i>a priori</i> probability of inflicting/taking at most this many hits, in percent.

Intuitively, this is a measure of how randomness affected this side.
Values between 0 and 50 suggest the number of hits was less than expected.
Values between 50 and 100 suggest the number of hits was more than expected.

Green values indicate this side fared better than expected.
Red values indicate this side fared worse than expected.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Cell {
    Damage,
    Hits { time: usize, direction: usize },
    Percentile,
}

impl Cell {
    pub(super) fn at(section: usize, time: usize, direction: usize, from_right: f32, score_width: f32) -> Option<Self> {
        if section == 0 {
            return Some(Self::Damage);
        }
        if from_right <= score_width {
            return Some(Self::Percentile);
        }
        // Both labels have a five-pixel border in the native row.
        (from_right >= score_width + 10.).then_some(Self::Hits { time, direction })
    }

    pub(super) fn text(self, stats: &SideStatistics, locale: &Locale) -> String {
        let key = match self {
            Self::Damage => DAMAGE,
            Self::Hits { .. } => HITS,
            Self::Percentile => PERCENTILE,
        };
        let mut text = locale.ui(key).trim_start_matches("stats dialog^").to_owned();
        if let Self::Hits { time, direction } = self {
            let counts = [&stats.overall, &stats.turn][time];
            let chances = &counts[direction].chances;
            text.push_str("\n\n");
            text.push_str(locale.ui("Actual hit rates, by chance to hit:"));
            if chances.is_empty() {
                text.push('\n');
                text.push_str(locale.ui("(no attacks have taken place yet)"));
            }
            for (chance, &(attempts, hits)) in chances {
                let rate = probability(f64::from(hits) / f64::from(attempts));
                write!(text, "\n{chance}%: {rate}% (N={attempts})").unwrap();
            }
        }
        text
    }
}

#[derive(Default)]
pub(super) struct Hover {
    cell: Option<Cell>,
    origin: Vec2,
    since: f64,
    label: Option<Label>,
}

impl Hover {
    fn ready(&mut self, cell: Option<Cell>, mouse: Vec2, now: f64) -> Option<Cell> {
        // GUI2 restarts its 50 ms timer for pointer travel over five pixels.
        let moved = (mouse - self.origin).abs().max_element() > 5.;
        if self.cell != cell || (self.label.is_none() && moved) {
            self.cell = cell;
            self.origin = mouse;
            self.since = now;
            self.label = None;
        }
        cell.filter(|_| now - self.since >= 0.05)
    }

    pub(super) fn draw(&mut self, cell: Option<Cell>, mouse: Vec2, canvas: Vec2, font: Option<&Font>,
        make_label: impl Fn(Cell, f32) -> Label)
    {
        let Some(cell) = self.ready(cell, mouse, get_time()) else { return };
        let label = self.label.get_or_insert_with(|| {
            let mut width = canvas.x.min(450.);
            let mut label = make_label(cell, width - 30.);
            while label.size.y + 30. > canvas.y && width < canvas.x {
                width = (width * 2.).min(canvas.x);
                label = make_label(cell, width - 30.);
            }
            label
        });
        let size = (label.size + Vec2::splat(30.)).min(canvas);
        let at = placement(self.origin, size, canvas);
        // window_tooltip_large.cfg, window_definition id=tooltip.
        draw_rectangle(at.x, at.y, size.x, size.y, BLACK);
        draw_rectangle(at.x + 1., at.y + 1., size.x - 2., size.y - 2., Color::from_rgba(76,76,76,255));
        draw_rectangle(at.x + 1., at.y + 2., size.x - 3., size.y - 3., Color::from_rgba(35,35,40,255));
        draw_rectangle(at.x + 1., at.y + 1., 2., size.y - 2., Color::from_rgba(162,127,68,255));
        draw_rectangle(at.x + 1., at.y + 1., 2., 1., Color::from_rgba(185,158,75,255));
        label.draw(at + Vec2::splat(15.), 0., size.y - 30., font);
    }
}

fn placement(mouse: Vec2, size: Vec2, canvas: Vec2) -> Vec2 {
    let x = (mouse.x + 20.).min(canvas.x - size.x);
    let below = mouse.y + 25.;
    let above = mouse.y - size.y - 15.;
    let y = if below + size.y < canvas.y { below } else if above >= 0. { above } else { canvas.y - size.y };
    vec2(x, y).floor()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statistics_hit_tooltips_use_the_hovered_period_direction_and_chance() {
        let mut stats = SideStatistics::default();
        stats.overall[0].chances.insert(70, (3, 2));
        stats.overall[0].chances.insert(40, (2, 0));
        stats.turn[1].chances.insert(60, (4, 4));
        let locale = Locale::default();
        let tip = |section, time, direction, offset| {
            Cell::at(section, time, direction, offset, 25.).unwrap().text(&stats, &locale)
        };
        assert!(tip(1,0,0,68.).ends_with("Actual hit rates, by chance to hit:\n40%: 0.0% (N=2)\n70%: 66.7% (N=3)"));
        assert!(tip(1,1,1,68.).ends_with("Actual hit rates, by chance to hit:\n60%: 100% (N=4)"));
        assert!(tip(1,0,1,68.).ends_with("(no attacks have taken place yet)"));
        assert!(tip(1,1,0,68.).ends_with("(no attacks have taken place yet)"));
        assert!(tip(0,0,0,12.).contains("hitpoints inflicted/taken"));
        assert!(tip(1,0,1,12.).starts_with("The <i>a priori</i> probability"));
        assert_eq!(Cell::at(1, 0, 0, 30., 25.), None);
    }

    #[test]
    fn statistics_hover_follows_the_gui2_delay_and_flips_above_the_lower_edge() {
        let mut hover = Hover::default();
        let point = vec2(700., 520.);
        let cell = Some(Cell::Percentile);
        assert_eq!(hover.ready(cell, point, 0.), None);
        assert_eq!(hover.ready(cell, point, 0.04), None);
        assert_eq!(hover.ready(cell, point, 0.05), cell);
        assert_eq!(hover.ready(Some(Cell::Damage), point, 0.06), None);
        assert_eq!(hover.ready(None, point, 1.), None);
        assert_eq!(placement(point, vec2(450., 180.), vec2(800., 600.)), vec2(350., 325.));
    }
}
