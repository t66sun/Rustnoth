use engine_lite::hex::Hex;

const COLUMN_SPACING: f32 = 0.75;
const ODD_COLUMN_SHIFT: f32 = 0.5;
const NATIVE_TILE_SIZE: f32 = 72.0;
const MAX_TILE_SIZE: f32 = 144.0;
// data/game_config.cfg, Battle for Wesnoth 1.18.8.
pub const ZOOM_LEVELS: [f32; 9] = [16., 24., 36., 52., 72., 100., 144., 216., 288.];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Viewport {
    pub fn contains(&self, [x, y]: [f32; 2]) -> bool {
        (self.x..self.x + self.width).contains(&x) && (self.y..self.y + self.height).contains(&y)
    }
}

/// A fitted board with Wesnoth's southward shift on odd columns.
#[derive(Clone, Copy, Debug)]
pub struct BoardLayout {
    width: i32,
    height: i32,
    viewport: Viewport,
    origin: [f32; 2],
    screen_origin: [f32; 2],
    tile_size: f32,
    fitted_tile_size: f32,
    border: f32,
}

impl BoardLayout {
    /// Centers the board at the largest fitting size, up to 144 pixels per tile.
    pub fn fit(width: i32, height: i32, viewport: Viewport) -> Option<Self> {
        Self::fit_with_border(width, height, viewport, 0.0)
    }

    /// The default battlefield theme includes half a hex beyond each map edge.
    pub fn battlefield(width: i32, height: i32, viewport: Viewport) -> Option<Self> {
        Self::fit_with_border(width, height, viewport, 0.5)
    }

    fn fit_with_border(width: i32, height: i32, viewport: Viewport, border: f32) -> Option<Self> {
        let Viewport {
            x,
            y,
            width: available_width,
            height: available_height,
        } = viewport;
        if width <= 0
            || height <= 0
            || ![x, y, available_width, available_height]
                .into_iter()
                .all(f32::is_finite)
        {
            return None;
        }
        let [board_width, board_height] = board_extent(width, height);
        let tile_size = (available_width / (board_width + 2.0 * COLUMN_SPACING * border))
            .min(available_height / (board_height + 2.0 * border))
            .min(MAX_TILE_SIZE);
        if tile_size <= 0.0 {
            return None;
        }
        let origin = [
            x + (available_width - board_width * tile_size) / 2.0,
            y + (available_height - board_height * tile_size) / 2.0,
        ];
        Some(Self {
            width,
            height,
            viewport,
            origin,
            screen_origin: snap_origin(origin, tile_size),
            tile_size,
            fitted_tile_size: tile_size,
            border,
        })
    }

    /// Opens at the artwork's native resolution, with the focus hex in view.
    pub fn native_scale(&self, focus: Option<Hex>) -> Self {
        let viewport = self.viewport;
        let center = [viewport.x + viewport.width / 2.0, viewport.y + viewport.height / 2.0];
        let mut layout = self.with_projection([0.0, 0.0], NATIVE_TILE_SIZE);
        layout.fitted_tile_size = self.fitted_tile_size.min(layout.tile_size);
        let focus = focus.unwrap_or(Hex { x: self.width / 2, y: self.height / 2 });
        let [left, top] = layout.tile_origin(focus);
        layout.panned([center[0] - left - 36.0, center[1] - top - 36.0])
    }

    /// Reapply Wesnoth's scroll bounds at the current zoom when the map area changes size.
    pub fn resized(&self, viewport: Viewport) -> Option<Self> {
        let mut layout = Self::fit_with_border(self.width, self.height, viewport, self.border)?;
        layout.fitted_tile_size = layout.fitted_tile_size.min(self.tile_size);
        let origin = [
            viewport.x + (self.origin[0] - self.viewport.x),
            viewport.y + (self.origin[1] - self.viewport.y),
        ];
        Some(layout.with_pan(origin, self.tile_size, [0.0, 0.0]))
    }

    /// Scales around a screen point, between the fitted size and 144 pixels per tile.
    pub fn zoomed_at(&self, [x, y]: [f32; 2], factor: f32) -> Self {
        if factor <= 0.0 || ![x, y, factor].into_iter().all(f32::is_finite) {
            return *self;
        }
        let tile_size = (self.tile_size * factor).clamp(
            self.fitted_tile_size.min(self.tile_size),
            MAX_TILE_SIZE.max(self.tile_size),
        );
        if tile_size == self.tile_size {
            return *self;
        }
        let scale = tile_size / self.tile_size;
        let [left, top] = self.origin;
        self.with_projection([x + (left - x) * scale, y + (top - y) * scale], tile_size)
    }

    /// Set an absolute zoom around a map-space center. The stock zoom commands
    /// can shrink a small map below its fitted size or enlarge tiles to 288px.
    pub fn with_camera(&self, [x, y, size]: [f32; 3]) -> Self {
        if size <= 0. || ![x, y, size].into_iter().all(f32::is_finite) {
            return *self;
        }
        let size = size.clamp(self.fitted_tile_size.min(ZOOM_LEVELS[0]), ZOOM_LEVELS[8]);
        self.with_pan([
            self.viewport.x + self.viewport.width * 0.5 - x * size,
            self.viewport.y + self.viewport.height * 0.5 - y * size,
        ], size, [0., 0.])
    }

    /// Translates the board within the fitted viewport, centering any axis that fits.
    pub fn panned(&self, delta: [f32; 2]) -> Self {
        self.with_pan(self.origin, self.tile_size, delta)
    }

    fn with_pan(self, [x, y]: [f32; 2], size: f32, [dx, dy]: [f32; 2]) -> Self {
        let [width, height] = board_extent(self.width, self.height);
        let viewport = self.viewport;
        let origin = [
            pan_axis(
                x + dx, viewport.x, viewport.width, width * size,
                size * COLUMN_SPACING * self.border,
            ),
            pan_axis(y + dy, viewport.y, viewport.height, height * size, size * self.border),
        ];
        self.with_projection(origin, size)
    }

    fn with_projection(self, origin: [f32; 2], tile_size: f32) -> Self {
        Self {
            origin,
            screen_origin: snap_origin(origin, tile_size),
            tile_size,
            ..self
        }
    }

    /// The width and height of one hex's square sprite.
    pub fn tile_size(&self) -> f32 {
        self.tile_size
    }

    /// Screen coordinates of the top-left corner of a hex's sprite.
    pub fn tile_origin(&self, hex: Hex) -> [f32; 2] {
        let [left, top] = self.screen_origin;
        [
            left + hex.x as f32 * COLUMN_SPACING * self.tile_size,
            top
                + (hex.y as f32 + hex.x.rem_euclid(2) as f32 * ODD_COLUMN_SHIFT) * self.tile_size,
        ]
    }

    /// Maps a screen point to a playable hex, including the sloped sprite edges.
    pub fn hex_at(&self, point: [f32; 2]) -> Option<Hex> {
        self.hit_test(point, 0)
    }

    /// Editor region tools can target the stored one-hex map border.
    pub fn editor_hex_at(&self, point: [f32; 2]) -> Option<Hex> {
        self.hit_test(point, 1)
    }

    fn hit_test(&self, [x, y]: [f32; 2], border: i32) -> Option<Hex> {
        let [left, top] = self.screen_origin;
        let x = (x - left) / self.tile_size;
        let y = (y - top) / self.tile_size;
        let margin = border as f32;
        if !(-margin..self.width as f32 + 1.0 + margin).contains(&x)
            || !(-margin..self.height as f32 + 0.5 + margin).contains(&y)
        {
            return None;
        }

        // Each column pair repeats the same cross section. The even hex spans
        // from the left sloped edge to its mirror on the right.
        let pair_width = 2.0 * COLUMN_SPACING;
        let pair = (x / pair_width).floor() as i64;
        let x_in_pair = x.rem_euclid(pair_width);
        let y_in_row = y.rem_euclid(1.0);
        let left_edge = (y_in_row - ODD_COLUMN_SHIFT).abs() / 2.0;
        let column_offset = if x_in_pair < left_edge {
            -1
        } else if x_in_pair < 1.0 - left_edge {
            0
        } else {
            1
        };
        let column = pair * 2 + column_offset;
        let upper_odd_hex = column_offset != 0 && y_in_row < ODD_COLUMN_SHIFT;
        let row = y.floor() as i64 - upper_odd_hex as i64;

        let margin = i64::from(border);
        if !(-margin..i64::from(self.width) + margin).contains(&column)
            || !(-margin..i64::from(self.height) + margin).contains(&row)
        {
            return None;
        }
        Some(Hex { x: column as i32, y: row as i32 })
    }
}

fn snap_origin(origin: [f32; 2], tile_size: f32) -> [f32; 2] {
    // At the stock 72px zoom, SDL blits the original sprite to whole pixels.
    // Retain the fractional camera position so slow scrolling still accumulates.
    if tile_size == NATIVE_TILE_SIZE { origin.map(f32::floor) } else { origin }
}

fn pan_axis(position: f32, start: f32, viewport: f32, board: f32, margin: f32) -> f32 {
    if board + 2.0 * margin <= viewport {
        start + (viewport - board) / 2.0
    } else {
        position.clamp(start + viewport - board - margin, start + margin)
    }
}

fn board_extent(width: i32, height: i32) -> [f32; 2] {
    let stagger = if width > 1 { ODD_COLUMN_SHIFT } else { 0.0 };
    [
        1.0 + (width - 1) as f32 * COLUMN_SPACING,
        height as f32 + stagger,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout() -> BoardLayout {
        let viewport = Viewport { x: 40.0, y: 30.0, width: 230.0, height: 180.0 };
        BoardLayout::fit(3, 2, viewport).unwrap()
    }

    #[test]
    fn fits_native_sprite_extents_and_shifts_odd_columns_south() {
        let layout = layout();
        assert_eq!(layout.tile_size(), 72.0);
        assert_eq!(layout.tile_origin(Hex { x: 0, y: 0 }), [65.0, 30.0]);
        assert_eq!(layout.tile_origin(Hex { x: 1, y: 0 }), [119.0, 66.0]);
        assert_eq!(layout.tile_origin(Hex { x: 2, y: 0 }), [173.0, 30.0]);
    }

    #[test]
    fn editor_hit_testing_includes_the_authored_border() {
        let layout = layout();
        for hex in [Hex { x: -1, y: -1 }, Hex { x: 3, y: 2 }, Hex { x: 1, y: -1 }] {
            let [left, top] = layout.tile_origin(hex);
            let point = [left + 36.0, top + 36.0];
            assert_eq!(layout.editor_hex_at(point), Some(hex));
            assert_eq!(layout.hex_at(point), None);
        }
    }

    #[test]
    fn zoom_preserves_the_anchored_hex_and_clamps_to_the_fitted_size() {
        let fit = layout();
        let anchor = [137.0, 84.0];
        let hex = Hex { x: 1, y: 0 };
        assert_eq!(fit.hex_at(anchor), Some(hex));

        let zoomed = fit.zoomed_at(anchor, 3.0);
        assert_eq!(zoomed.tile_size(), 144.0);
        assert_eq!(zoomed.hex_at(anchor), Some(hex));
        assert_eq!(zoomed.tile_origin(hex), [101.0, 48.0]);

        let restored = zoomed.zoomed_at(anchor, 0.25);
        assert_eq!(restored.tile_size(), fit.tile_size());
        assert_eq!(restored.tile_origin(hex), fit.tile_origin(hex));
    }

    #[test]
    fn battlefield_fits_the_native_south_guard_map_export_and_half_hex_border() {
        let viewport = Viewport { x: 0.0, y: 0.0, width: 1584.0, height: 1764.0 };
        let map = BoardLayout::battlefield(28, 23, viewport).unwrap();
        assert_eq!(map.tile_size(), 72.0);
        assert_eq!(map.tile_origin(Hex { x: 0, y: 0 }), [27.0, 36.0]);
        assert_eq!(map.hex_at([10.0, 20.0]), None);
    }

    #[test]
    fn opens_on_the_leader_at_native_scale_and_centers_small_maps() {
        let viewport = Viewport { x: 12.0, y: 20.0, width: 640.0, height: 480.0 };
        let focus = Hex { x: 18, y: 21 };
        let large = BoardLayout::fit(50, 50, viewport).unwrap().native_scale(Some(focus));
        assert_eq!(large.tile_size(), 72.0);
        assert_eq!(large.tile_origin(focus), [296.0, 224.0]);
        assert_eq!(large.hex_at([332.0, 260.0]), Some(focus));
        let small = BoardLayout::fit(2, 1, viewport).unwrap().native_scale(None);
        assert_eq!(small.tile_size(), 72.0);
        assert_eq!(small.tile_origin(Hex { x: 0, y: 0 }), [269.0, 206.0]);
    }

    #[test]
    fn an_odd_height_battlefield_samples_whole_art_pixels_at_native_zoom() {
        let viewport = Viewport { x: 0.0, y: 27.0, width: 1018.0, height: 793.0 };
        let focus = Hex { x: 18, y: 21 };
        let mut map = BoardLayout::battlefield(50, 50, viewport).unwrap().native_scale(Some(focus));
        assert_eq!(map.tile_origin(focus), [473.0, 387.0]);
        for _ in 0..4 { map = map.panned([0.25, 0.25]); }
        assert_eq!(map.tile_origin(focus), [474.0, 388.0]);
        assert_eq!(map.hex_at([510.0, 424.0]), Some(focus));
    }

    #[test]
    fn camera_changes_prepare_the_origin_used_by_tiles_and_hit_testing() {
        let fitted_viewport = Viewport { x: 0.5, y: -0.25, width: 450.0, height: 396.0 };
        let fitted = BoardLayout::fit(8, 5, fitted_viewport).unwrap();
        assert_eq!(fitted.screen_origin, [0.0, -1.0]);

        let viewport = Viewport { x: 0.5, y: 0.25, width: 400.0, height: 300.0 };
        let native = BoardLayout::battlefield(20, 20, viewport)
            .unwrap()
            .native_scale(Some(Hex { x: 5, y: 5 }));
        assert_eq!(native.screen_origin, [-106.0, -282.0]);

        let first = native.panned([0.25, 0.25]);
        assert_eq!(first.screen_origin, native.screen_origin);
        let shifted = first.panned([0.5, 0.5]);
        assert_eq!(shifted.screen_origin, [-105.0, -281.0]);
        let border = Hex { x: -1, y: -1 };
        assert_eq!(shifted.tile_origin(border), [-159.0, -317.0]);
        assert_eq!(shifted.editor_hex_at([-123.0, -281.0]), Some(border));

        let larger_viewport = Viewport { x: 8.75, y: 4.75, width: 420.0, height: 340.0 };
        let resized = shifted.resized(larger_viewport).unwrap();
        assert_eq!(resized.screen_origin, [-97.0, -277.0]);
        let zoomed = resized.zoomed_at([0.0, 0.0], 1.25);
        assert_eq!(zoomed.screen_origin, [-120.625, -345.625]);
        assert_eq!(zoomed.tile_origin(Hex { x: 0, y: 0 }), zoomed.screen_origin);
    }

    #[test]
    fn fits_a_small_board_at_the_zoom_ceiling() {
        let viewport = Viewport { x: 0.0, y: 0.0, width: 600.0, height: 500.0 };
        let layout = BoardLayout::fit(1, 1, viewport).unwrap();
        assert_eq!(layout.tile_size(), 144.0);
        assert_eq!(layout.tile_origin(Hex { x: 0, y: 0 }), [228.0, 178.0]);
    }

    #[test]
    fn picks_centers_and_the_neighbor_across_a_sloped_edge() {
        let layout = layout();
        for y in 0..2 {
            for x in 0..3 {
                let hex = Hex { x, y };
                let [left, top] = layout.tile_origin(hex);
                assert_eq!(layout.hex_at([left + 36.0, top + 36.0]), Some(hex));
            }
        }
        assert_eq!(layout.hex_at([120.0, 67.0]), Some(Hex { x: 0, y: 0 }));
        assert_eq!(layout.hex_at([146.0, 70.0]), Some(Hex { x: 1, y: 0 }));
    }

    #[test]
    fn rejects_board_margin_and_cut_corners() {
        let layout = layout();
        for point in [[45.0, 80.0], [66.0, 31.0], [141.0, 32.0], [186.0, 204.0]] {
            assert_eq!(layout.hex_at(point), None, "{point:?}");
        }
    }
}
