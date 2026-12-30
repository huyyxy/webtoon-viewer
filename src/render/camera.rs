use crate::interaction::{DisplayMode, PAGE_FRACTION, ViewAction};
use eframe::egui::{self, Pos2, Rect, Vec2, vec2};

pub struct Camera {
    center: [f64; 2],
    scale: f64,
    mode: DisplayMode,
    // Remember the point in the source image, even if the sidebar changes width.
    before_actual: Option<(DisplayMode, [f64; 2], f64)>,
    pending: Option<ViewAction>,
    viewport: Vec2,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            center: [0.; 2],
            scale: 1.,
            mode: DisplayMode::Auto,
            before_actual: None,
            pending: None,
            viewport: Vec2::ZERO,
        }
    }
}

impl Camera {
    // Slides (including associated images) and DICOM always open in overview.
    pub(crate) const MEDICAL_AUTO_MODE: DisplayMode = DisplayMode::Fit;

    pub fn mode(&self) -> DisplayMode {
        self.mode
    }

    pub fn action(&mut self, action: ViewAction) {
        self.pending = Some(action);
    }

    // Decide from display dimensions, including EXIF orientation. Never depend
    // on whether a preview, a full decode or temporary PNG storage is ready.
    fn resolved(&self, size: [f64; 2], raster: bool) -> DisplayMode {
        if !raster && self.mode == DisplayMode::Auto {
            Self::MEDICAL_AUTO_MODE
        } else {
            self.mode.resolve(size)
        }
    }

    pub fn is_overview(&self, size: [f64; 2]) -> bool {
        self.resolved(size, true) == DisplayMode::Fit
    }

    // Re-evaluate live fit modes after a resize, without resetting the reading
    // position on every frame or on completion of progressive decoding.
    pub fn layout(&mut self, rect: Rect, size: [f64; 2], dpi: f32, raster: bool) {
        let action = self.pending.take();
        if let Some(ViewAction::Mode(mode)) = action {
            if mode == DisplayMode::Actual {
                self.actual_size(dpi, rect, size);
            } else {
                if mode == DisplayMode::Auto || self.resolved(size, raster) == DisplayMode::Fit {
                    self.center = [0.; 2];
                }
                self.mode = mode;
                self.before_actual = None;
            }
        }
        let mode = self.resolved(size, raster);
        // Keep the first visible row/column when opening or resizing the sidebar.
        let previous = std::mem::replace(&mut self.viewport, rect.size());
        if previous != rect.size() && previous != Vec2::ZERO && action.is_none() {
            let reading_axis = match mode {
                DisplayMode::Width => Some(1),
                DisplayMode::Height => Some(0),
                _ => None,
            };
            if let Some(axis) = reading_axis {
                let start = self.center[axis] - f64::from(previous[axis]) * 0.5 / self.scale;
                let next = f64::from(rect.size()[1 - axis]) / size[1 - axis];
                self.center[axis] = start.max(0.) + f64::from(rect.size()[axis]) * 0.5 / next;
            }
        }
        self.scale = match mode {
            DisplayMode::Width => f64::from(rect.width()) / size[0],
            DisplayMode::Height => f64::from(rect.height()) / size[1],
            DisplayMode::Fit => Self::fit_scale(rect, size) * crate::interaction::FIT_FRACTION,
            DisplayMode::Actual => 1. / f64::from(dpi),
            DisplayMode::Custom => self.scale,
            DisplayMode::Auto => unreachable!(),
        };
        self.clamp(size, rect);
        let Some(action) = action else { return };
        match action {
            ViewAction::Mode(_) => {}
            ViewAction::Pan(delta) => self.translate(delta, size, rect),
            ViewAction::Zoom(factor) => self.zoom(factor.into(), rect.center(), rect, size),
            ViewAction::Page(_) | ViewAction::Home | ViewAction::End => {
                let x = size[0] * self.scale > f64::from(rect.width()) + 0.01;
                let y = size[1] * self.scale > f64::from(rect.height()) + 0.01;
                let axis = usize::from(!x || (y && size[1] >= size[0]));
                self.center[axis] = match action {
                    ViewAction::Page(dir) => {
                        self.center[axis]
                            + f64::from(dir * PAGE_FRACTION * rect.size()[axis]) / self.scale
                    }
                    ViewAction::Home => 0.,
                    _ => size[axis],
                };
                self.clamp(size, rect);
            }
        }
    }

    fn fit_scale(rect: Rect, size: [f64; 2]) -> f64 {
        (f64::from(rect.width()) / size[0]).min(f64::from(rect.height()) / size[1])
    }

    #[cfg(test)]
    pub fn fit(&mut self, rect: Rect, size: [f64; 2]) {
        self.action(ViewAction::Mode(DisplayMode::Fit));
        self.layout(rect, size, 1., false);
    }

    pub fn actual_size(&mut self, dpi: f32, rect: Rect, size: [f64; 2]) {
        if self.mode != DisplayMode::Actual {
            self.before_actual = Some((self.mode, self.center, self.scale));
        }
        self.mode = DisplayMode::Actual;
        self.scale = 1. / f64::from(dpi);
        self.clamp(size, rect);
    }

    pub fn toggle_actual(
        &mut self,
        anchor: Pos2,
        rect: Rect,
        size: [f64; 2],
        dpi: f32,
        raster: bool,
    ) {
        if let Some((mode, center, scale)) = self.before_actual.take() {
            self.mode = mode;
            self.center = center;
            self.scale = scale;
            self.layout(rect, size, dpi, raster);
        } else {
            let old = self.scale;
            let center = self.center;
            self.actual_size(dpi, rect, size);
            self.anchor(anchor, rect, size, old, center);
        }
    }

    pub fn interact(
        &mut self,
        response: &egui::Response,
        size: [f64; 2],
        raster: bool,
        slices: bool,
    ) {
        let ctx = &response.ctx;
        let dpi = ctx.pixels_per_point();
        let rect = response.rect;
        let old_scale = self.scale;
        self.layout(rect, size, dpi, raster);
        if response.dragged_by(egui::PointerButton::Primary)
            || response.dragged_by(egui::PointerButton::Middle)
        {
            self.translate(response.drag_delta(), size, rect);
        }
        if response.hovered() {
            let anchor = response.hover_pos().unwrap_or(rect.center());
            let (scroll, factor) = ctx.input(|i| (i.smooth_scroll_delta, i.zoom_delta()));
            if response.double_clicked() {
                self.toggle_actual(anchor, rect, size, dpi, raster);
            } else if factor != 1. {
                self.zoom(f64::from(factor), anchor, rect, size);
            } else if !slices && scroll != Vec2::ZERO {
                self.translate(scroll, size, rect);
            }
        }
        if self.scale != old_scale {
            ctx.request_repaint();
        }
    }

    pub fn pixel_scale(&self) -> f64 {
        self.scale
    }

    pub fn translate(&mut self, delta: Vec2, size: [f64; 2], rect: Rect) {
        self.center[0] -= f64::from(delta.x) / self.scale;
        self.center[1] -= f64::from(delta.y) / self.scale;
        self.clamp(size, rect);
    }

    pub fn zoom(&mut self, factor: f64, anchor: Pos2, rect: Rect, size: [f64; 2]) {
        let old = self.scale;
        let minimum = (Self::fit_scale(rect, size) * 0.2).min(old);
        self.scale = (old * factor).clamp(minimum, 48_f64.max(old));
        self.mode = DisplayMode::Custom;
        self.before_actual = None;
        self.anchor(anchor, rect, size, old, self.center);
    }

    fn anchor(&mut self, anchor: Pos2, rect: Rect, size: [f64; 2], old: f64, mut center: [f64; 2]) {
        let offset = anchor - rect.center();
        let diff = 1. / old - 1. / self.scale;
        center[0] += f64::from(offset.x) * diff;
        center[1] += f64::from(offset.y) * diff;
        self.center = center;
        self.clamp(size, rect);
    }

    fn clamp(&mut self, size: [f64; 2], rect: Rect) {
        for (i, viewport) in [rect.width(), rect.height()].into_iter().enumerate() {
            let half = f64::from(viewport) * 0.5 / self.scale;
            self.center[i] = if 2. * half >= size[i] {
                size[i] * 0.5
            } else {
                self.center[i].clamp(half, size[i] - half)
            };
        }
    }

    pub fn project(&self, rect: Rect, image: [f64; 4]) -> Rect {
        let center = rect.center();
        let point = |x: f64, y: f64| {
            center
                + vec2(
                    ((x - self.center[0]) * self.scale) as f32,
                    ((y - self.center[1]) * self.scale) as f32,
                )
        };
        Rect::from_min_max(point(image[0], image[1]), point(image[2], image[3]))
    }

    pub fn center_on(&mut self, point: [f64; 2], size: [f64; 2]) {
        self.center = [point[0].clamp(0., size[0]), point[1].clamp(0., size[1])];
    }

    pub fn visible(&self, rect: Rect) -> [f64; 4] {
        let w = f64::from(rect.width()) * 0.5 / self.scale;
        let h = f64::from(rect.height()) * 0.5 / self.scale;
        [
            self.center[0] - w,
            self.center[1] - h,
            self.center[0] + w,
            self.center[1] + h,
        ]
    }
}

#[cfg(test)]
mod camera_tests {
    use super::*;
    use egui::pos2;
    #[test]
    fn automatic_layout_tracks_the_first_visible_row_or_column_on_resize() {
        let mut cam = Camera::default();
        for size in [[1200., 5291.], [5291., 1200.]] {
            let axis = usize::from(size[1] > size[0]);
            let rect = Rect::from_min_size(Pos2::ZERO, vec2(450., 300.));
            cam.action(ViewAction::Mode(DisplayMode::Auto));
            cam.layout(rect, size, 2., true);
            assert!(cam.visible(rect)[axis].abs() < 1e-6);
            cam.action(ViewAction::Page(1.));
            cam.layout(rect, size, 2., true);
            let start = cam.visible(rect)[axis];
            assert!((start * cam.scale - f64::from(rect.size()[axis]) * 0.9).abs() < 0.01);
            let wider = Rect::from_min_size(Pos2::ZERO, vec2(700., 500.));
            cam.layout(wider, size, 2., true);
            assert!((cam.visible(wider)[axis] - start).abs() < 1e-6);
            cam.action(ViewAction::End);
            cam.layout(wider, size, 2., true);
            assert!((cam.visible(wider)[axis + 2] - size[axis]).abs() < 1e-6);
            cam.action(ViewAction::Home);
            cam.layout(wider, size, 2., true);
            assert!(cam.visible(wider)[axis].abs() < 1e-6);
        }
    }

    #[test]
    fn slide_overview_and_manual_fit_modes_ignore_image_aspect_threshold() {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));
        let size = [1200., 9000.];
        let mut cam = Camera::default();
        cam.layout(rect, size, 2., false);
        assert!(cam.visible(rect)[1] < 0.);
        for (mode, scale) in [
            (DisplayMode::Width, 800. / 1200.),
            (DisplayMode::Height, 600. / 9000.),
            (DisplayMode::Actual, 0.5),
            (DisplayMode::Fit, 0.96 * 600. / 9000.),
        ] {
            cam.action(ViewAction::Mode(mode));
            cam.layout(rect, size, 2., false);
            assert_eq!(cam.mode(), mode);
            assert!((cam.scale - scale).abs() < 1e-6);
        }
    }

    #[test]
    fn long_image_opens_at_top_and_stops_scrolling_at_both_ends() {
        let rect = Rect::from_min_size(pos2(10., 20.), vec2(961., 750.));
        let size = [1200., 91980.];
        let mut cam = Camera::default();
        cam.layout(rect, size, 1., true);
        let image = cam.project(rect, [0., 0., size[0], size[1]]);
        assert_eq!(image.min, rect.min);
        assert_eq!(image.width(), rect.width());
        cam.translate(vec2(0., -500.), size, rect);
        assert!((cam.visible(rect)[1] * cam.pixel_scale() - 500.).abs() < 0.001);
        cam.translate(vec2(0., -100000.), size, rect);
        assert!((cam.visible(rect)[3] - size[1]).abs() < 0.001);
        cam.translate(vec2(0., 100000.), size, rect);
        assert!(cam.visible(rect)[1].abs() < 0.001);
        cam.fit(rect, size);
        assert!(cam.visible(rect)[1] < 0. && cam.visible(rect)[3] > size[1]);
    }
    #[test]
    fn native_scale_preserves_center_and_pixel_aspect() {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(600., 400.));
        for dpi in [1., 1.5, 2.] {
            let mut cam = Camera::default();
            cam.fit(rect, [1000., 1500.]);
            cam.translate(vec2(25., 35.), [1000., 1500.], rect);
            let center = cam.center;
            cam.actual_size(dpi, rect, [1000., 1500.]);
            let projected = cam.project(rect, [100., 100., 110., 115.]);
            assert!((projected.width() * dpi - 10.).abs() < 0.001);
            assert!((projected.height() * dpi - 15.).abs() < 0.001);
            assert_eq!(cam.center, center);
            assert_eq!(cam.mode(), DisplayMode::Actual);
        }
    }
}
