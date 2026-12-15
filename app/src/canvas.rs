//! Interactive canvas: rulers, pan/zoom, selection, move/resize/rotate,
//! snapping, dot grid and canvas-height handle.

use cprint_doc::{
    CoalesceKey, Guide, GuideAxis, ModuleGrid, ObjectId, ObjectKind, PaintPoint, PaintStroke,
    SceneObject, Transform,
};
use egui::{Color32, Pos2, Rect, Sense, Stroke, Vec2};

use crate::state::{App, DrawTool, Units, ViewMode};
use crate::util;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    NW,
    N,
    NE,
    E,
    SE,
    S,
    SW,
    W,
    Rotate,
}

pub enum CanvasDrag {
    Move {
        start: Pos2,
        originals: Vec<(ObjectId, Transform)>,
        primary_bbox: (f32, f32, f32, f32),
        moved: bool,
    },
    Resize {
        id: ObjectId,
        handle: Handle,
        original: Transform,
        start: Pos2,
        is_text: bool,
        original_text_height: Option<f32>,
        /// Module grid of a code object: resizing keeps both axes on whole
        /// printer dots.
        code_grid: Option<ModuleGrid>,
        /// The symbol may stretch by axis (properties switch): otherwise the
        /// resize keeps square modules.
        code_unlocked: bool,
    },
    Rotate {
        id: ObjectId,
        original: Transform,
        start_angle: f32,
        changed: bool,
    },
    Pan {
        start: Pos2,
        start_pan: Vec2,
    },
    CanvasHeight {
        start_y: f32,
        start_h: u32,
        changed: bool,
        /// Screen y of the canvas top, kept fixed while the bottom edge moves.
        top: f32,
    },
    Marquee {
        start: Pos2,
        current: Pos2,
    },
    Paint {
        id: ObjectId,
        stroke_index: usize,
        start: (f32, f32),
        erase: bool,
        /// Pixel pencil: integer source pixels, one printer dot wide.
        pixel: bool,
    },
    Guide {
        id: u64,
        axis: GuideAxis,
        coord: f32,
        last: Pos2,
        moved: bool,
        created: bool,
    },
}

fn min_text_height(app: &App) -> f32 {
    app.config.config.editor.min_text_height_dots.max(1.0)
}

/// Screen-space positions of the eight resize handles plus the rotate handle.
pub fn handle_points(
    t: &Transform,
    canvas_to_screen: impl Fn(Pos2) -> Pos2,
    zoom: f32,
) -> Vec<(Handle, Pos2)> {
    let (cx, cy) = t.center();
    let rad = t.rotation_deg.to_radians();
    let (s, c) = rad.sin_cos();
    let rh = 20.0 / zoom;
    let local = [
        (Handle::NW, 0.0, 0.0),
        (Handle::N, t.w * 0.5, 0.0),
        (Handle::NE, t.w, 0.0),
        (Handle::E, t.w, t.h * 0.5),
        (Handle::SE, t.w, t.h),
        (Handle::S, t.w * 0.5, t.h),
        (Handle::SW, 0.0, t.h),
        (Handle::W, 0.0, t.h * 0.5),
        (Handle::Rotate, t.w * 0.5, -rh),
    ];
    local
        .iter()
        .map(|(handle, lx, ly)| {
            let dx = lx - t.w * 0.5;
            let dy = ly - t.h * 0.5;
            let wx = cx + dx * c - dy * s;
            let wy = cy + dx * s + dy * c;
            (*handle, canvas_to_screen(Pos2::new(wx, wy)))
        })
        .collect()
}

fn hit_handle(app: &App, screen: Pos2, origin: Pos2, zoom: f32) -> Option<Handle> {
    let id = app.primary_selection()?;
    let obj = app.doc.object(id)?;
    if obj.locked {
        return None;
    }
    let to_screen = |p: Pos2| Pos2::new(origin.x + p.x * zoom, origin.y + p.y * zoom);
    let pix = obj.pixel_scale().is_some();
    let mut best: Option<(Handle, f32)> = None;
    for (handle, pos) in handle_points(&obj.transform, to_screen, zoom) {
        if pix && handle != Handle::Rotate {
            continue;
        }
        let d = pos.distance(screen);
        if d <= 14.0 && best.map(|(_, bd)| d < bd).unwrap_or(true) {
            best = Some((handle, d));
        }
    }
    best.map(|(h, _)| h)
}

fn objects_at(app: &App, canvas: Pos2) -> Vec<ObjectId> {
    app.doc
        .objects
        .iter()
        .rev()
        .filter(|o| o.visible && o.transform.contains_point(canvas.x, canvas.y))
        .map(|o| o.id)
        .collect()
}

fn hit_object(app: &App, canvas: Pos2) -> Option<ObjectId> {
    app.doc
        .objects
        .iter()
        .rev()
        .find(|o| o.visible && o.transform.contains_point(canvas.x, canvas.y))
        .map(|o| o.id)
}

fn rotated_rect(t: &Transform) -> Vec<Pos2> {
    let (cx, cy) = t.center();
    let rad = t.rotation_deg.to_radians();
    let (s, c) = rad.sin_cos();
    let hw = t.w * 0.5;
    let hh = t.h * 0.5;
    [(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)]
        .iter()
        .map(|(dx, dy)| Pos2::new(cx + dx * c - dy * s, cy + dx * s + dy * c))
        .collect()
}

/// Maps a canvas position to source-image pixel coordinates plus the local
/// dots-per-source-pixel scale. Returns `None` outside the object.
fn canvas_to_source(app: &App, obj: &SceneObject, canvas: Pos2) -> Option<(f32, f32, f32)> {
    let (asset_id, crop) = match &obj.kind {
        ObjectKind::Image { asset_id, crop, .. } => (*asset_id, *crop),
        ObjectKind::PixToPix { asset_id, .. } => (*asset_id, None),
        _ => return None,
    };
    let asset = app.doc.asset(asset_id)?;
    let t = obj.transform;
    let (cx, cy) = t.center();
    let rad = -t.rotation_deg.to_radians();
    let (s, c) = rad.sin_cos();
    let dx = canvas.x - cx;
    let dy = canvas.y - cy;
    let lx = dx * c - dy * s;
    let ly = dx * s + dy * c;
    let mut u = (lx + t.w * 0.5) / t.w.max(0.001);
    let mut v = (ly + t.h * 0.5) / t.h.max(0.001);
    if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
        return None;
    }
    if t.flip_h {
        u = 1.0 - u;
    }
    if t.flip_v {
        v = 1.0 - v;
    }
    let (sx0, sy0, sw, sh) = match crop {
        Some(c) => (c.x, c.y, c.w.max(1.0), c.h.max(1.0)),
        None => (
            0.0,
            0.0,
            asset.width.max(1) as f32,
            asset.height.max(1) as f32,
        ),
    };
    let scale = t.w / sw;
    Some((sx0 + u * sw, sy0 + v * sh, scale.max(0.001)))
}

fn draw_target(app: &App, press: Pos2) -> Option<(ObjectId, (f32, f32, f32))> {
    if !matches!(
        app.tool,
        DrawTool::Pencil | DrawTool::PixelPencil | DrawTool::Eraser
    ) {
        return None;
    }
    let id = app.primary_selection()?;
    let obj = app.doc.object(id)?;
    let source = canvas_to_source(app, obj, press)?;
    Some((id, source))
}

/// Integer pixel path between two source points (Bresenham), inclusive.
/// The pixel pencil stores actual source pixels instead of interpolated
/// subpixel positions, so one step is exactly one printer dot.
fn pixel_line(from: (f32, f32), to: (f32, f32)) -> Vec<PaintPoint> {
    let (mut x0, mut y0) = (from.0.round() as i32, from.1.round() as i32);
    let (x1, y1) = (to.0.round() as i32, to.1.round() as i32);
    let dx = (x1 - x0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let dy = -(y1 - y0).abs();
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;
    let mut points = Vec::new();
    loop {
        points.push(PaintPoint {
            x: x0 as f32,
            y: y0 as f32,
        });
        if x0 == x1 && y0 == y1 {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x0 += sx;
        }
        if e2 <= dx {
            err += dx;
            y0 += sy;
        }
    }
    points
}

/// Extend a pixel-pencil stroke to `target`. Shift rewrites the whole stroke
/// as a straight line from `start`; otherwise only the new segment is added.
fn extend_pixel_stroke(
    points: &mut Vec<PaintPoint>,
    start: (f32, f32),
    target: (f32, f32),
    shift: bool,
) {
    if shift || points.is_empty() {
        points.clear();
        points.push(PaintPoint {
            x: start.0,
            y: start.1,
        });
    }
    let from = points.last().map(|p| (p.x, p.y)).unwrap_or(start);
    for point in pixel_line(from, target) {
        let duplicate = points
            .last()
            .is_some_and(|last| last.x == point.x && last.y == point.y);
        if !duplicate {
            points.push(point);
        }
    }
}

/// Paint target for a plain click: the selected image under the cursor, or
/// the topmost visible image/Pix-to-pix when nothing suitable is selected.
fn click_paint_target(app: &App, canvas: Pos2) -> Option<(ObjectId, (f32, f32, f32))> {
    if let Some(target) = draw_target(app, canvas) {
        return Some(target);
    }
    let id = hit_object(app, canvas)?;
    let obj = app.doc.object(id)?;
    if !matches!(
        obj.kind,
        ObjectKind::Image { .. } | ObjectKind::PixToPix { .. }
    ) {
        return None;
    }
    canvas_to_source(app, obj, canvas).map(|source| (id, source))
}

fn snap_targets(app: &App, exclude: &[ObjectId]) -> (Vec<f32>, Vec<f32>) {
    let w = app.paper_width_dots() as f32;
    let h = app.doc.canvas_height_dots as f32;
    // Guides come first so they win ties against paper/object edges.
    let mut xs: Vec<f32> = app
        .doc
        .guides_on_axis(GuideAxis::Vertical)
        .map(|(_, g)| g.coord)
        .collect();
    let mut ys: Vec<f32> = app
        .doc
        .guides_on_axis(GuideAxis::Horizontal)
        .map(|(_, g)| g.coord)
        .collect();
    xs.extend([0.0, w * 0.5, w]);
    ys.extend([0.0, h * 0.5, h]);
    for obj in &app.doc.objects {
        if exclude.contains(&obj.id) || !obj.visible {
            continue;
        }
        let (x0, y0, x1, y1) = obj.transform.rotated_bounds();
        xs.extend([x0, (x0 + x1) * 0.5, x1]);
        ys.extend([y0, (y0 + y1) * 0.5, y1]);
    }
    (xs, ys)
}

fn best_snap(value: f32, targets: &[f32], threshold: f32) -> Option<f32> {
    targets
        .iter()
        .map(|t| t - value)
        .filter(|d| d.abs() <= threshold)
        .min_by(|a, b| {
            a.abs()
                .partial_cmp(&b.abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
}

pub const GUIDE_HIT_PX: f32 = 6.0;

/// Ruler gutters in screen space. The top strip owns the top-left corner,
/// matching `draw_rulers`, which paints it last.
pub fn ruler_gutter(p: Pos2, full: Rect, view: Rect) -> Option<GuideAxis> {
    if p.x < full.left() || p.x > full.right() || p.y < full.top() || p.y > full.bottom() {
        return None;
    }
    if p.y < view.top() {
        // Horizontal ruler runs along x and produces a horizontal guide y=const.
        return Some(GuideAxis::Horizontal);
    }
    if p.x < view.left() {
        // Vertical ruler runs along y and produces a vertical guide x=const.
        return Some(GuideAxis::Vertical);
    }
    None
}

/// Coordinate of a new guide pulled out of a ruler. The screen strip decides
/// the axis even when a zoomed paper lies underneath it.
pub fn guide_from_gutter(
    p: Pos2,
    full: Rect,
    view: Rect,
    origin: Pos2,
    zoom: f32,
) -> Option<Guide> {
    if !zoom.is_finite() || zoom <= 0.0 {
        return None;
    }
    let axis = ruler_gutter(p, full, view)?;
    let coord = match axis {
        GuideAxis::Vertical => (p.x - origin.x) / zoom,
        GuideAxis::Horizontal => (p.y - origin.y) / zoom,
    };
    if !coord.is_finite() {
        return None;
    }
    // `id` is assigned by Document::add_guide; 0 here is a temporary value.
    Some(Guide { id: 0, axis, coord })
}

/// Nearest guide line to a screen point within `tol` pixels.
pub fn hit_guide(p: Pos2, guides: &[Guide], origin: Pos2, zoom: f32, tol: f32) -> Option<usize> {
    if !zoom.is_finite() || zoom <= 0.0 {
        return None;
    }
    let mut best: Option<(f32, usize)> = None;
    for (i, g) in guides.iter().enumerate() {
        let d = match g.axis {
            GuideAxis::Vertical => (p.x - (origin.x + g.coord * zoom)).abs(),
            GuideAxis::Horizontal => (p.y - (origin.y + g.coord * zoom)).abs(),
        };
        if d <= tol && best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, i));
        }
    }
    best.map(|(_, i)| i)
}

/// Grabbing an existing marker in a ruler strip must not create a duplicate.
pub fn hit_guide_marker(
    p: Pos2,
    guides: &[Guide],
    full: Rect,
    view: Rect,
    origin: Pos2,
    zoom: f32,
    tol: f32,
) -> Option<usize> {
    if !full.contains(p) {
        return None;
    }
    // A vertical guide's marker sits on the TOP ruler (it marks an x
    // position); a horizontal guide's marker sits on the LEFT ruler. Test
    // both bands independently so a marker in the top-left corner square is
    // still grabbable regardless of which strip owns the corner.
    let in_top = (view.top() - 9.0..view.top() + 3.0).contains(&p.y);
    let in_left = (view.left() - 9.0..view.left() + 3.0).contains(&p.x);
    if !in_top && !in_left {
        return None;
    }
    hit_guide(p, guides, origin, zoom, tol).filter(|&i| {
        (in_top && guides[i].axis == GuideAxis::Vertical)
            || (in_left && guides[i].axis == GuideAxis::Horizontal)
    })
}

/// A guide is removed when dropped in a ruler strip (even if the paper is
/// underneath it) or outside the printable paper area.
pub fn guide_drop_removes(p: Pos2, full: Rect, view: Rect, paper_rect: Rect) -> bool {
    ruler_gutter(p, full, view).is_some() || !paper_rect.contains(p)
}

pub fn guide_segment(g: Guide, view: Rect, origin: Pos2, zoom: f32) -> (Pos2, Pos2) {
    match g.axis {
        GuideAxis::Vertical => {
            let x = origin.x + g.coord * zoom;
            (Pos2::new(x, view.top()), Pos2::new(x, view.bottom()))
        }
        GuideAxis::Horizontal => {
            let y = origin.y + g.coord * zoom;
            (Pos2::new(view.left(), y), Pos2::new(view.right(), y))
        }
    }
}

/// Fractional value for the live drag label; `format_length` in panels.rs
/// rounds too aggressively for a guide being positioned by hand.
pub fn format_guide_value(dots: f32, units: Units, dpi: f32) -> String {
    match units {
        Units::Mm => format!("{:.2} мм", util::dots_to_mm(dots, dpi)),
        Units::Dots => format!("{dots:.1} px"),
    }
}

pub fn guide_label_anchor(p: Pos2, full: Rect, size: Vec2) -> Pos2 {
    Pos2::new(
        (p.x + 14.0)
            .min(full.right() - size.x - 2.0)
            .max(full.left() + 2.0),
        (p.y + 14.0)
            .min(full.bottom() - size.y - 2.0)
            .max(full.top() + 2.0),
    )
}

/// Pan-y that keeps the paper's top edge at the same screen y when its
/// height changes. Heights are dots; zoom is screen px per dot. `i64` avoids
/// wrapping when the new height is much smaller than the old one.
pub fn pan_y_keep_top(old_h: u32, new_h: u32, pan_y: f32, zoom: f32) -> f32 {
    let delta = (new_h as i64 - old_h as i64) as f32;
    pan_y + delta * 0.5 * zoom
}

/// Keep at least `overlap_px` of the paper inside the viewport on both axes.
/// Centring on `view.center() + pan` is the canvas convention (see `show`).
pub fn clamp_pan_to_keep_paper_visible(view: Rect, pan: Vec2, size: Vec2, overlap_px: f32) -> Vec2 {
    if size.x <= 0.0 || size.y <= 0.0 {
        return pan;
    }
    let mut centre = view.center() + pan;
    for axis in 0..2 {
        let (span, min, max, limit) = if axis == 0 {
            (
                size.x,
                view.left(),
                view.right(),
                overlap_px.min(size.x * 0.5),
            )
        } else {
            (
                size.y,
                view.top(),
                view.bottom(),
                overlap_px.min(size.y * 0.5),
            )
        };
        let coord = if axis == 0 { centre.x } else { centre.y };
        let clamped = coord.clamp(min + limit - span * 0.5, max - limit + span * 0.5);
        if axis == 0 {
            centre.x = clamped;
        } else {
            centre.y = clamped;
        }
    }
    centre - view.center()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreviewPlacement {
    pub rect: Rect,
    pub uv: Rect,
}

/// Place a texture rendered for `rendered_h` dots inside a paper rect for
/// `current_h` dots without changing the on-screen size of one dot. V=0 is the
/// logical top (`upload_gray` writes top-down, `upload_packed` un-rotates the
/// printer's 180° raster). Grow: old ink stays 1:1 at the top and the new
/// bottom is blank. Shrink: crop old bottom rows. Never rescale.
pub fn preview_placement(
    paper_rect: Rect,
    zoom: f32,
    rendered_h: u32,
    current_h: u32,
    base_uv: Rect,
) -> Option<PreviewPlacement> {
    if rendered_h == 0 || current_h == 0 || zoom <= 0.0 {
        return None; // no metadata: hide rather than guess
    }
    if rendered_h == current_h {
        return Some(PreviewPlacement {
            rect: paper_rect,
            uv: base_uv,
        });
    }
    if current_h > rendered_h {
        let h = (rendered_h as f32 * zoom).min(paper_rect.height());
        let rect = Rect::from_min_size(paper_rect.min, Vec2::new(paper_rect.width(), h));
        return Some(PreviewPlacement { rect, uv: base_uv });
    }
    let uv = Rect::from_min_max(
        Pos2::new(base_uv.min.x, 0.0),
        Pos2::new(
            base_uv.max.x,
            (current_h as f32 / rendered_h as f32).clamp(0.0, 1.0),
        ),
    );
    Some(PreviewPlacement {
        rect: paper_rect,
        uv,
    })
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let full = ui.available_rect_before_wrap();
    if full.width() < 40.0 || full.height() < 40.0 {
        return;
    }
    let resp = ui.allocate_rect(full, Sense::click_and_drag());
    let painter = ui.painter().clone();

    let ruler_top = 22.0;
    let ruler_left = 28.0;
    let view = Rect::from_min_max(
        Pos2::new(full.left() + ruler_left, full.top() + ruler_top),
        full.max,
    );
    app.canvas_view = view;

    let cw = app.paper_width_dots() as f32;
    let ch = app.doc.canvas_height_dots as f32;

    if app.fit_pending {
        let zx = (view.width() - 24.0) / cw;
        let zy = (view.height() - 24.0) / ch;
        app.zoom = zx.min(zy).clamp(crate::state::ZOOM_MIN, 8.0);
        app.pan = Vec2::ZERO;
        app.fit_pending = false;
    }

    let size = Vec2::new(cw * app.zoom, ch * app.zoom);
    let origin = view.center() + app.pan - size * 0.5;

    // ---------------- wheel: pan on X/Y, zoom with Ctrl/Cmd ----------------
    if resp.hovered() {
        let (scroll, zoom_delta, pointer, zoom_key) = ui.input(|i| {
            (
                i.smooth_scroll_delta,
                i.zoom_delta(),
                i.pointer.hover_pos(),
                i.modifiers.ctrl || i.modifiers.command || i.modifiers.mac_cmd,
            )
        });
        match wheel_pan_delta(scroll.x, scroll.y, zoom_delta, zoom_key) {
            Some((dx, dy)) => app.pan += Vec2::new(dx, dy),
            None if zoom_delta != 1.0 => {
                let p = pointer.unwrap_or(view.center());
                zoom_around(app, &view, &origin, p, zoom_delta, cw, ch);
            }
            None => {}
        }
    }
    // Recompute after zoom. When only the paper height changed, pull the
    // viewport back so a previously off-centre paper cannot leave the view.
    let zoom = app.zoom;
    let size = Vec2::new(cw * zoom, ch * zoom);
    if app.viewport_height_dots != app.doc.canvas_height_dots {
        if !matches!(app.canvas_drag, Some(CanvasDrag::CanvasHeight { .. })) {
            app.pan = clamp_pan_to_keep_paper_visible(view, app.pan, size, 24.0);
        }
        app.viewport_height_dots = app.doc.canvas_height_dots;
    }
    let mut origin = view.center() + app.pan - size * 0.5;
    if let Some(CanvasDrag::CanvasHeight { top, .. }) = &app.canvas_drag {
        origin.y = *top;
    }
    let paper_rect = Rect::from_min_size(origin, size);
    let to_screen = move |p: Pos2| Pos2::new(origin.x + p.x * zoom, origin.y + p.y * zoom);
    let to_canvas = move |p: Pos2| Pos2::new((p.x - origin.x) / zoom, (p.y - origin.y) / zoom);
    {
        let paper_dots = Rect::from_min_size(Pos2::ZERO, Vec2::new(cw, ch));
        let seen =
            Rect::from_min_max(to_canvas(view.min), to_canvas(view.max)).intersect(paper_dots);
        app.visible_dots = if seen.width() > 0.0 && seen.height() > 0.0 {
            seen
        } else {
            Rect::NOTHING
        };
    }

    let pointer = resp.interact_pointer_pos();
    let alt = ui.input(|i| i.modifiers.alt);
    let shift = ui.input(|i| i.modifiers.shift);
    let space = ui.input(|i| i.key_down(egui::Key::Space));
    let middle = ui.input(|i| i.pointer.middle_down());

    // ---------------- drag start ----------------
    let press = ui
        .input(|i| i.pointer.press_origin())
        .or(pointer)
        .unwrap_or(view.center());
    if resp.drag_started() {
        app.selection.retain(|id| app.doc.object(*id).is_some());
        // A gesture that never saw `drag_stopped` (focus loss, a modal opening
        // mid-drag) would otherwise make every later gesture think the canvas
        // is still busy. A fresh drag start is authoritative.
        app.canvas_drag = None;
    }
    // Ruler markers and lines are grabbable, but an explicit paint or pan
    // intent always wins over a guide crossing the sheet.
    if resp.drag_started()
        && app.canvas_drag.is_none()
        && !middle
        && !space
        && !matches!(app.tool, DrawTool::Hand | DrawTool::Zoom)
    {
        let marker = hit_guide_marker(press, &app.doc.guides, full, view, origin, zoom, 8.0);
        let captured = if let Some(i) = marker {
            Some((app.doc.guides[i], false))
        } else if let Some(g) = guide_from_gutter(press, full, view, origin, zoom) {
            app.doc
                .add_guide(g.axis, g.coord)
                .map(|id| (Guide { id, ..g }, true))
        } else if view.contains(press) && app.tool == DrawTool::Select {
            hit_guide(press, &app.doc.guides, origin, zoom, GUIDE_HIT_PX)
                .map(|i| (app.doc.guides[i], false))
        } else {
            None
        };
        if let Some((g, created)) = captured {
            app.canvas_drag = Some(CanvasDrag::Guide {
                id: g.id,
                axis: g.axis,
                coord: g.coord,
                last: press,
                moved: false,
                created,
            });
        }
    }
    // The ruler gutters are not part of the sheet: do not start an invisible
    // paint/selection there just because the paper is panned underneath them.
    let guide_blocks_sheet = app.tool == DrawTool::Select
        && !space
        && !middle
        && hit_guide(press, &app.doc.guides, origin, zoom, GUIDE_HIT_PX).is_some();
    let hand_pan = space || middle || app.tool == DrawTool::Hand;
    if resp.drag_started()
        && view.contains(press)
        && app.canvas_drag.is_none()
        && !guide_blocks_sheet
        && app.tool != DrawTool::Zoom
    {
        // egui reports `drag_started` only after the pointer has already moved.
        // Hit-test the *press* position, otherwise a fast drag off a handle is
        // interpreted as a drag of the object underneath (wrong layer/action).
        // Middle-click and space-drag are pan gestures, never paint: without
        // this guard the paint branch below runs first and a middle drag over
        // the selected image draws with the pencil/eraser.
        let paint_target = if hand_pan {
            None
        } else {
            draw_target(app, to_canvas(press))
        };
        if let Some((id, (sx, sy, scale))) = paint_target {
            let erase = app.tool == DrawTool::Eraser;
            let pixel = app.tool == DrawTool::PixelPencil;
            let size = if pixel {
                1.0
            } else {
                (app.brush_dots / scale).max(1.0)
            };
            let start = if pixel {
                (sx.round(), sy.round())
            } else {
                (sx, sy)
            };
            let stroke = PaintStroke {
                points: vec![PaintPoint {
                    x: start.0,
                    y: start.1,
                }],
                size,
                erase,
            };
            let stroke_index = if let Some(obj) = app.doc.object_mut(id) {
                match &mut obj.kind {
                    ObjectKind::Image { paint, .. } | ObjectKind::PixToPix { paint, .. } => {
                        paint.push(stroke);
                        paint.len() - 1
                    }
                    _ => 0,
                }
            } else {
                0
            };
            app.canvas_drag = Some(CanvasDrag::Paint {
                id,
                stroke_index,
                start,
                erase,
                pixel,
            });
            app.render_dirty = true;
            app.last_change = std::time::Instant::now();
        } else if hand_pan {
            app.canvas_drag = Some(CanvasDrag::Pan {
                start: press,
                start_pan: app.pan,
            });
        } else if full.contains(press) {
            if let Some(handle) = hit_handle(app, press, origin, app.zoom) {
                if let Some(id) = app.primary_selection() {
                    if let Some(obj) = app.doc.object(id) {
                        let original = obj.transform;
                        if handle == Handle::Rotate {
                            let (cx, cy) = original.center();
                            let center = to_screen(Pos2::new(cx, cy));
                            app.canvas_drag = Some(CanvasDrag::Rotate {
                                id,
                                original,
                                start_angle: (press.y - center.y).atan2(press.x - center.x),
                                changed: false,
                            });
                        } else {
                            let is_text = matches!(&obj.kind, ObjectKind::Text(_));
                            let original_text_height = match &obj.kind {
                                ObjectKind::Text(t) => Some(t.height_dots),
                                _ => None,
                            };
                            let code_grid = match &obj.kind {
                                ObjectKind::Code(code) => {
                                    let bytes =
                                        code.resolve().unwrap_or_else(|_| code.bytes.clone());
                                    crate::util::code_grid(code, &bytes).ok().or_else(|| {
                                        // Invalid draft: keep the last known
                                        // grid instead of unlocking the aspect.
                                        let dots_x = code.module_dots_x() as f32;
                                        let dots_y = code.module_dots_y() as f32;
                                        let quiet_x = code
                                            .quiet_zone_modules
                                            .min(cprint_render::MAX_QUIET_ZONE_MODULES);
                                        let quiet_y = code
                                            .quiet_zone_y_modules()
                                            .min(cprint_render::MAX_QUIET_ZONE_MODULES);
                                        let units = |span: f32, dot: f32| {
                                            (span / dot).round().max(1.0) as u32
                                        };
                                        Some(ModuleGrid {
                                            cols: units(obj.transform.w, dots_x)
                                                .saturating_sub(2 * quiet_x)
                                                .max(1),
                                            rows: units(obj.transform.h, dots_y)
                                                .saturating_sub(2 * quiet_y)
                                                .max(1),
                                        })
                                    })
                                }
                                _ => None,
                            };
                            let code_unlocked = matches!(
                                &obj.kind,
                                ObjectKind::Code(code) if !code.lock_aspect
                            );
                            app.canvas_drag = Some(CanvasDrag::Resize {
                                id,
                                handle,
                                original,
                                start: to_canvas(press),
                                is_text,
                                original_text_height,
                                code_grid,
                                code_unlocked,
                            });
                        }
                    }
                }
            } else {
                // Not a handle: object hit-test also uses the press position.
                let p = press;
                let canvas_p = to_canvas(p);
                if let Some(id) = hit_object(app, canvas_p) {
                    let already = app.is_selected(id);
                    if shift {
                        app.toggle_selection(id);
                    } else if !already {
                        app.select_only(id);
                    }
                    let originals: Vec<(ObjectId, Transform)> = app
                        .doc
                        .objects
                        .iter()
                        .filter(|o| app.selection.contains(&o.id) && !o.locked && o.visible)
                        .map(|o| (o.id, o.transform))
                        .collect();
                    let primary_bbox = app
                        .primary_selection()
                        .and_then(|pid| app.doc.object(pid))
                        .map(|o| o.transform.rotated_bounds())
                        .unwrap_or((0.0, 0.0, 0.0, 0.0));
                    app.canvas_drag = Some(CanvasDrag::Move {
                        start: canvas_p,
                        originals,
                        primary_bbox,
                        moved: false,
                    });
                } else if (p.y - paper_rect.bottom()).abs() <= 10.0
                    && p.x >= paper_rect.left() - 10.0
                    && p.x <= paper_rect.right() + 10.0
                {
                    // Empty bottom margin: canvas-height handle.
                    app.canvas_drag = Some(CanvasDrag::CanvasHeight {
                        start_y: p.y,
                        start_h: app.doc.canvas_height_dots,
                        changed: false,
                        top: paper_rect.top(),
                    });
                } else {
                    if !shift {
                        app.clear_selection();
                    }
                    app.canvas_drag = Some(CanvasDrag::Marquee {
                        start: canvas_p,
                        current: canvas_p,
                    });
                }
            }
        }
    }

    // Middle-button pan fallback (some compositors do not report a drag start).
    if resp.dragged_by(egui::PointerButton::Middle) && app.canvas_drag.is_none() {
        app.pan += ui.input(|i| i.pointer.delta());
    }

    // ---------------- drag update ----------------
    let mut snap_guides: Vec<(Pos2, Pos2)> = Vec::new();
    if let Some(p) = pointer {
        if let Some(mut drag) = app.canvas_drag.take() {
            match &mut drag {
                CanvasDrag::Pan { start, start_pan } => {
                    app.pan = *start_pan + (p - *start);
                }
                CanvasDrag::Move {
                    start,
                    originals,
                    primary_bbox,
                    moved,
                } => {
                    let cur = to_canvas(p);
                    let mut dx = cur.x - start.x;
                    let mut dy = cur.y - start.y;
                    if app.snap_enabled && !alt {
                        let threshold = 6.0 / app.zoom;
                        let ids: Vec<ObjectId> = originals.iter().map(|(id, _)| *id).collect();
                        let (xs, ys) = snap_targets(app, &ids);
                        let (x0, y0, x1, y1) = *primary_bbox;
                        let mut best_x: Option<(f32, f32)> = None;
                        for edge in [x0, (x0 + x1) * 0.5, x1] {
                            if let Some(d) = best_snap(edge + dx, &xs, threshold) {
                                if best_x.map(|(bd, _)| d.abs() < bd.abs()).unwrap_or(true) {
                                    best_x = Some((d, edge));
                                }
                            }
                        }
                        if let Some((d, edge)) = best_x {
                            dx += d;
                            let gx = to_screen(Pos2::new(edge + dx, 0.0)).x;
                            snap_guides
                                .push((Pos2::new(gx, view.top()), Pos2::new(gx, view.bottom())));
                        }
                        let mut best_y: Option<(f32, f32)> = None;
                        for edge in [y0, (y0 + y1) * 0.5, y1] {
                            if let Some(d) = best_snap(edge + dy, &ys, threshold) {
                                if best_y.map(|(bd, _)| d.abs() < bd.abs()).unwrap_or(true) {
                                    best_y = Some((d, edge));
                                }
                            }
                        }
                        if let Some((d, edge)) = best_y {
                            dy += d;
                            let gy = to_screen(Pos2::new(0.0, edge + dy)).y;
                            snap_guides
                                .push((Pos2::new(view.left(), gy), Pos2::new(view.right(), gy)));
                        }
                    }
                    for (id, original) in originals.iter() {
                        if let Some(obj) = app.doc.object_mut(*id) {
                            obj.transform.x = original.x + dx;
                            obj.transform.y = original.y + dy;
                        }
                    }
                    *moved = dx.abs() > 0.01 || dy.abs() > 0.01;
                    app.render_dirty = true;
                    app.last_change = std::time::Instant::now();
                }
                CanvasDrag::Resize {
                    id,
                    handle,
                    original,
                    start,
                    is_text,
                    original_text_height,
                    code_grid,
                    code_unlocked,
                } => {
                    let cur = to_canvas(p);
                    let code_aspect = if *code_unlocked {
                        None
                    } else {
                        code_grid
                            .map(|grid| Vec2::new(grid.cols.max(1) as f32, grid.rows.max(1) as f32))
                    };
                    let res = resize_transform(
                        original,
                        *handle,
                        cur - *start,
                        *is_text,
                        min_text_height(app),
                        shift,
                        code_aspect,
                    );
                    // Resize keeps its own anchor-preserving local-axis math;
                    // snapping is applied to moves, where rotated bounds are
                    // available and cannot corrupt the preserved edge.
                    let mut t = res.transform;
                    if let Some(obj) = app.doc.object_mut(*id) {
                        if *is_text && res.clamped_min {
                            app.min_text_warn_until = Some(
                                std::time::Instant::now() + std::time::Duration::from_millis(450),
                            );
                        }
                        if *is_text {
                            if let ObjectKind::Text(text) = &mut obj.kind {
                                let scale = if original.h > 0.0 {
                                    t.h / original.h
                                } else {
                                    1.0
                                };
                                match handle {
                                    Handle::E | Handle::W => {
                                        text.block_width_dots = Some(t.w.max(1.0));
                                    }
                                    Handle::N | Handle::S => {
                                        if let Some(h0) = original_text_height {
                                            text.height_dots = (*h0 * scale).max(1.0);
                                        }
                                    }
                                    _ => {
                                        if let Some(h0) = original_text_height {
                                            text.height_dots = (*h0 * scale).max(1.0);
                                        }
                                        if let Some(bw) = text.block_width_dots {
                                            text.block_width_dots = Some((bw * scale).max(1.0));
                                        }
                                    }
                                }
                            }
                        }
                        if let Some(grid) = code_grid {
                            if let ObjectKind::Code(code) = &mut obj.kind {
                                let extra_x = code
                                    .quiet_zone_modules
                                    .min(cprint_render::MAX_QUIET_ZONE_MODULES)
                                    .saturating_mul(2);
                                // Code 128 has no vertical quiet zone.
                                let extra_y = code
                                    .quiet_zone_y_modules()
                                    .min(cprint_render::MAX_QUIET_ZONE_MODULES)
                                    .saturating_mul(2);
                                let units_x = grid.cols.saturating_add(extra_x).max(1);
                                let units_y = grid.rows.saturating_add(extra_y).max(1);
                                let (dots_x, dots_y) = if *code_unlocked {
                                    // Each axis snaps to its own whole-dot
                                    // module; the renderer supports rectangular
                                    // modules, so the cells may differ.
                                    let max_x = (cprint_render::MAX_CODE_SIDE_DOTS / units_x)
                                        .clamp(1, cprint_render::MAX_CODE_SIDE_DOTS);
                                    let max_y = (cprint_render::MAX_CODE_SIDE_DOTS / units_y)
                                        .clamp(1, cprint_render::MAX_CODE_SIDE_DOTS);
                                    let x = (t.w / units_x as f32).round().clamp(1.0, max_x as f32)
                                        as u32;
                                    let y = (t.h / units_y as f32).round().clamp(1.0, max_y as f32)
                                        as u32;
                                    (x, y)
                                } else {
                                    let max_dots = util::max_code_module_dots(
                                        units_x,
                                        units_y,
                                        cprint_render::MAX_CODE_SIDE_DOTS,
                                    );
                                    // Take the step from the axis the user
                                    // dragged; the other follows the aspect.
                                    let step = match *handle {
                                        Handle::E | Handle::W => t.w / units_x as f32,
                                        Handle::N | Handle::S => t.h / units_y as f32,
                                        _ => (t.w / units_x as f32).max(t.h / units_y as f32),
                                    };
                                    let dots = ((step.round().max(1.0)) as u32).min(max_dots);
                                    (dots, dots)
                                };
                                code.module_dots = dots_x;
                                code.module_dots_y =
                                    if *code_unlocked { Some(dots_y) } else { None };
                                let width = units_x.saturating_mul(dots_x) as f32;
                                let height = units_y.saturating_mul(dots_y) as f32;
                                // Quantising each axis changes the anchor too.
                                // Shift the centre in local axes so the
                                // opposite edge/corner stays where it was.
                                let (delta_w, delta_h) = (width - t.w, height - t.h);
                                let (cx, cy) = t.center();
                                let rad = original.rotation_deg.to_radians();
                                let (s, c) = rad.sin_cos();
                                let (lx, ly) = match *handle {
                                    Handle::E => (0.5, 0.0),
                                    Handle::W => (-0.5, 0.0),
                                    Handle::N => (0.0, -0.5),
                                    Handle::S => (0.0, 0.5),
                                    Handle::SE => (0.5, 0.5),
                                    Handle::SW => (-0.5, 0.5),
                                    Handle::NE => (0.5, -0.5),
                                    Handle::NW | Handle::Rotate => (-0.5, -0.5),
                                };
                                let (wx, wy) = (
                                    (lx * delta_w) * c - (ly * delta_h) * s,
                                    (lx * delta_w) * s + (ly * delta_h) * c,
                                );
                                t.x = cx + wx - width * 0.5;
                                t.y = cy + wy - height * 0.5;
                                t.w = width;
                                t.h = height;
                            }
                        }
                        obj.transform = t;
                        if obj.pixel_scale().is_some() {
                            // Integer position for pixel-exact objects.
                            obj.transform.x = obj.transform.x.round();
                            obj.transform.y = obj.transform.y.round();
                        }
                    }
                    if *is_text {
                        app.sync_text_bounds(*id);
                    }
                    app.render_dirty = true;
                    app.last_change = std::time::Instant::now();
                }
                CanvasDrag::Rotate {
                    id,
                    original,
                    start_angle,
                    changed,
                } => {
                    let (cx, cy) = original.center();
                    let center = to_screen(Pos2::new(cx, cy));
                    let angle = (p.y - center.y).atan2(p.x - center.x);
                    let mut deg = original.rotation_deg + (angle - *start_angle).to_degrees();
                    if shift {
                        deg = (deg / 15.0).round() * 15.0;
                    }
                    deg = deg.rem_euclid(360.0);
                    if let Some(obj) = app.doc.object_mut(*id) {
                        obj.transform.rotation_deg = deg;
                    }
                    *changed = true;
                    app.render_dirty = true;
                    app.last_change = std::time::Instant::now();
                }
                CanvasDrag::CanvasHeight {
                    start_y,
                    start_h,
                    changed,
                    ..
                } => {
                    let delta_dots = (p.y - *start_y) / app.zoom;
                    let mut h = (*start_h as f32 + delta_dots).round() as i64;
                    h = h.clamp(
                        cprint_doc::MIN_CANVAS_HEIGHT_DOTS as i64,
                        cprint_doc::MAX_CANVAS_HEIGHT_DOTS as i64,
                    );
                    if let Some(max_mm) = app.paper.max_length_mm {
                        let max_dots = (max_mm * app.dots_per_mm()).round() as i64;
                        h = h.min(max_dots.max(cprint_doc::MIN_CANVAS_HEIGHT_DOTS as i64));
                    }
                    app.set_canvas_height(h as u32);
                    *changed = true;
                    app.render_dirty = true;
                    app.last_change = std::time::Instant::now();
                }
                CanvasDrag::Paint {
                    id,
                    stroke_index,
                    start,
                    erase: _,
                    pixel,
                } => {
                    let Some(obj) = app.doc.object(*id).cloned() else {
                        return;
                    };
                    let Some((sx, sy, _)) = canvas_to_source(app, &obj, to_canvas(p)) else {
                        return;
                    };
                    let ctrl = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
                    let (mut nx, mut ny) = (sx, sy);
                    if ctrl {
                        if (nx - start.0).abs() >= (ny - start.1).abs() {
                            ny = start.1;
                        } else {
                            nx = start.0;
                        }
                    }
                    if *pixel {
                        nx = nx.round();
                        ny = ny.round();
                    }
                    if let Some(obj) = app.doc.object_mut(*id) {
                        if let ObjectKind::Image { paint, .. }
                        | ObjectKind::PixToPix { paint, .. } = &mut obj.kind
                        {
                            if let Some(stroke) = paint.get_mut(*stroke_index) {
                                if *pixel {
                                    // Connect whole source pixels: one printer
                                    // dot per step, no interpolated subpixels.
                                    extend_pixel_stroke(
                                        &mut stroke.points,
                                        *start,
                                        (nx, ny),
                                        shift,
                                    );
                                } else if shift {
                                    stroke.points = vec![
                                        PaintPoint {
                                            x: start.0,
                                            y: start.1,
                                        },
                                        PaintPoint { x: nx, y: ny },
                                    ];
                                } else if let Some(last) = stroke.points.last() {
                                    if (last.x - nx).abs() > 0.5 || (last.y - ny).abs() > 0.5 {
                                        stroke.points.push(PaintPoint { x: nx, y: ny });
                                    }
                                } else {
                                    stroke.points.push(PaintPoint { x: nx, y: ny });
                                }
                            }
                        }
                    }
                    app.render_dirty = true;
                    app.last_change = std::time::Instant::now();
                }
                CanvasDrag::Guide {
                    id,
                    axis,
                    coord,
                    last,
                    moved,
                    ..
                } => {
                    *last = p;
                    let cur = to_canvas(p);
                    let value = match axis {
                        GuideAxis::Vertical => cur.x,
                        GuideAxis::Horizontal => cur.y,
                    };
                    if app.doc.move_guide(*id, *axis, value) {
                        *coord = value;
                        *moved = true;
                    }
                    // Guides do not affect the raster: no render invalidation.
                }
                CanvasDrag::Marquee { current, .. } => {
                    *current = to_canvas(p);
                }
            }
            app.canvas_drag = Some(drag);
        }
    }

    // A release outside the window never reaches egui: `PointerGone` (and a
    // focus loss) must finish the gesture, otherwise `canvas_drag` stays set
    // and the next guide/object drag is silently blocked.
    let interrupted = ui.input(|i| {
        i.events.iter().any(|event| {
            matches!(event, egui::Event::PointerGone)
                || matches!(event, egui::Event::WindowFocused(false))
        })
    });
    if interrupted {
        if let Some(drag) = app.canvas_drag.take() {
            match drag {
                CanvasDrag::Move { moved, .. } => {
                    if moved {
                        app.record_edit(Some(CoalesceKey::document("move")));
                    }
                }
                CanvasDrag::Resize { id, .. } => {
                    app.record_edit(Some(CoalesceKey::new(Some(id), "resize")));
                }
                CanvasDrag::Rotate { id, changed, .. } => {
                    if changed {
                        app.record_edit(Some(CoalesceKey::new(Some(id), "rotate")));
                    }
                }
                CanvasDrag::CanvasHeight { changed, .. } => {
                    if changed {
                        app.pan = clamp_pan_to_keep_paper_visible(view, app.pan, size, 24.0);
                        app.record_edit(Some(CoalesceKey::document("canvas-height")));
                    }
                }
                CanvasDrag::Paint { id, .. } => {
                    app.record_edit(Some(CoalesceKey::new(Some(id), "paint")));
                }
                CanvasDrag::Guide {
                    id, created, moved, ..
                } => {
                    // Leaving the window must never delete a guide (that is
                    // reserved for dropping it back into the ruler).
                    if (created || moved) && app.doc.guide_index(id).is_some() {
                        app.record_guide_edit(Some(CoalesceKey::document("guide")));
                    }
                }
                CanvasDrag::Marquee { .. } | CanvasDrag::Pan { .. } => {}
            }
            app.history.break_coalescing();
        }
    }

    // ---------------- drag stop ----------------
    if resp.drag_stopped() {
        if let Some(drag) = app.canvas_drag.take() {
            match drag {
                CanvasDrag::Move { moved, .. } => {
                    if moved {
                        app.record_edit(Some(CoalesceKey::document("move")));
                    }
                }
                CanvasDrag::Resize { id, .. } => {
                    app.record_edit(Some(CoalesceKey::new(Some(id), "resize")));
                }
                CanvasDrag::Rotate { id, changed, .. } => {
                    if changed {
                        app.record_edit(Some(CoalesceKey::new(Some(id), "rotate")));
                    }
                }
                CanvasDrag::CanvasHeight { changed, .. } => {
                    if changed {
                        // The drag frames pinned the paper top and skipped the
                        // clamp; re-check visibility once the drag is released.
                        app.pan = clamp_pan_to_keep_paper_visible(view, app.pan, size, 24.0);
                        app.record_edit(Some(CoalesceKey::document("canvas-height")));
                    }
                }
                CanvasDrag::Paint { id, .. } => {
                    app.record_edit(Some(CoalesceKey::new(Some(id), "paint")));
                }
                CanvasDrag::Marquee { start, current }
                    if ((start.x - current.x).abs() > 1.0 || (start.y - current.y).abs() > 1.0) =>
                {
                    let r = Rect::from_two_pos(
                        Pos2::new(start.x.min(current.x), start.y.min(current.y)),
                        Pos2::new(start.x.max(current.x), start.y.max(current.y)),
                    );
                    for obj in &app.doc.objects {
                        if !obj.visible {
                            continue;
                        }
                        let (x0, y0, x1, y1) = obj.transform.rotated_bounds();
                        if r.intersects(Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1)))
                            && !app.selection.contains(&obj.id)
                        {
                            app.selection.push(obj.id);
                        }
                    }
                }
                CanvasDrag::Guide {
                    id,
                    axis,
                    last,
                    moved,
                    created,
                    ..
                } => {
                    let p = resp.interact_pointer_pos().unwrap_or(last);
                    let removed = guide_drop_removes(p, full, view, paper_rect)
                        && app.doc.remove_guide(id).is_some();
                    if !removed && app.doc.guide_index(id).is_some() {
                        let cur = to_canvas(p);
                        let value = match axis {
                            GuideAxis::Vertical => cur.x,
                            GuideAxis::Horizontal => cur.y,
                        };
                        app.doc.move_guide(id, axis, value);
                    }
                    // `move_guide` is intentionally idempotent, so rely on the
                    // drag flags rather than its return value for history.
                    if removed || ((created || moved) && app.doc.guide_index(id).is_some()) {
                        app.record_guide_edit(Some(CoalesceKey::document("guide")));
                    }
                }
                _ => {}
            }
            app.history.break_coalescing();
        }
    }
    // A plain click on a guide must not change selection underneath it.
    let guide_click = hit_guide(press, &app.doc.guides, origin, zoom, GUIDE_HIT_PX).is_some()
        || hit_guide_marker(press, &app.doc.guides, full, view, origin, zoom, 8.0).is_some();

    // ---------------- click (no drag) ----------------
    if resp.clicked_by(egui::PointerButton::Primary)
        && app.tool == DrawTool::Zoom
        && view.contains(press)
    {
        let factor = if alt { 0.8 } else { 1.25 };
        let p = resp.interact_pointer_pos().unwrap_or(press);
        zoom_around(app, &view, &origin, p, factor, cw, ch);
    }
    if resp.clicked_by(egui::PointerButton::Primary)
        && view.contains(press)
        && !guide_click
        && !matches!(app.tool, DrawTool::Hand | DrawTool::Zoom)
    {
        if let Some(p) = resp.interact_pointer_pos() {
            let canvas_p = to_canvas(p);
            // A single click is a one-point stroke, not only a drag start.
            let painted = if hand_pan {
                false
            } else {
                click_paint_target(app, canvas_p).is_some_and(|(id, (sx, sy, scale))| {
                    let erase = app.tool == DrawTool::Eraser;
                    let pixel = app.tool == DrawTool::PixelPencil;
                    let size = if pixel {
                        1.0
                    } else {
                        (app.brush_dots / scale).max(1.0)
                    };
                    let (x, y) = if pixel {
                        (sx.round(), sy.round())
                    } else {
                        (sx, sy)
                    };
                    let stroke = PaintStroke {
                        points: vec![PaintPoint { x, y }],
                        size,
                        erase,
                    };
                    let pushed = if let Some(obj) = app.doc.object_mut(id) {
                        match &mut obj.kind {
                            ObjectKind::Image { paint, .. }
                            | ObjectKind::PixToPix { paint, .. } => {
                                paint.push(stroke);
                                true
                            }
                            _ => false,
                        }
                    } else {
                        false
                    };
                    if pushed {
                        app.select_only(id);
                        app.render_dirty = true;
                        app.last_change = std::time::Instant::now();
                        app.record_edit(Some(CoalesceKey::new(Some(id), "paint")));
                    }
                    pushed
                })
            };
            if !painted {
                let alt = ui.input(|i| i.modifiers.alt);
                let hits = objects_at(app, canvas_p);
                if alt && hits.len() > 1 {
                    // Cycle through overlapping objects (helps picking the right layer).
                    let current = app.primary_selection();
                    let next = hits
                        .iter()
                        .position(|id| Some(*id) == current)
                        .map(|i| hits[(i + 1) % hits.len()])
                        .unwrap_or(hits[0]);
                    app.select_only(next);
                } else {
                    match hits.first().copied() {
                        Some(id) => {
                            if shift {
                                app.toggle_selection(id);
                            } else {
                                app.select_only(id);
                            }
                        }
                        None => {
                            if !shift {
                                app.clear_selection();
                            }
                        }
                    }
                }
            }
        }
    }
    if resp.double_clicked() && view.contains(press) && !guide_click {
        if let Some(id) = app.primary_selection() {
            if let Some(obj) = app.doc.object(id) {
                if matches!(obj.kind, ObjectKind::Text(_)) {
                    app.focus_text_request = true;
                    app.show_right = true;
                }
            }
        }
    }

    // Cursor feedback for the current hover target.
    if let Some(p) = resp.hover_pos() {
        let guide_axis = hit_guide_marker(p, &app.doc.guides, full, view, origin, zoom, 8.0)
            .map(|i| app.doc.guides[i].axis)
            .or_else(|| ruler_gutter(p, full, view))
            .or_else(|| {
                hit_guide(p, &app.doc.guides, origin, zoom, GUIDE_HIT_PX)
                    .map(|i| app.doc.guides[i].axis)
            });
        if let Some(axis) = guide_axis {
            ui.ctx().set_cursor_icon(match axis {
                GuideAxis::Vertical => egui::CursorIcon::ResizeHorizontal,
                GuideAxis::Horizontal => egui::CursorIcon::ResizeVertical,
            });
        } else if !view.contains(p) {
            // Ruler gutters are chrome, not a sheet interaction target.
        } else if app.tool == DrawTool::Zoom && view.contains(p) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ZoomIn);
        } else if app.tool != DrawTool::Select && draw_target(app, to_canvas(p)).is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        } else if space || middle || app.tool == DrawTool::Hand {
            ui.ctx()
                .set_cursor_icon(if matches!(app.canvas_drag, Some(CanvasDrag::Pan { .. })) {
                    egui::CursorIcon::Grabbing
                } else {
                    egui::CursorIcon::Grab
                });
        } else if let Some(handle) = hit_handle(app, p, origin, app.zoom) {
            ui.ctx().set_cursor_icon(match handle {
                Handle::N | Handle::S => egui::CursorIcon::ResizeVertical,
                Handle::E | Handle::W => egui::CursorIcon::ResizeHorizontal,
                Handle::NW | Handle::SE => egui::CursorIcon::ResizeNwSe,
                Handle::NE | Handle::SW => egui::CursorIcon::ResizeNeSw,
                Handle::Rotate => egui::CursorIcon::Grab,
            });
        } else if hit_object(app, to_canvas(p)).is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
    }

    // ---------------- painting ----------------
    painter.rect_filled(full, 0.0, Color32::from_rgb(18, 19, 22));
    // The ruler gutters are chrome: keep them on the root painter and draw
    // them last, while everything belonging to the sheet is clipped to view.
    let root_painter = painter.clone();
    let painter = painter.with_clip_rect(view);

    // Physical paper strip (wider than the printable area).
    let paper_mm = app.paper.paper_width_mm.max(0.0);
    let strip_w = (paper_mm * app.dots_per_mm() * app.zoom).max(paper_rect.width());
    let strip = Rect::from_center_size(
        Pos2::new(paper_rect.center().x, paper_rect.center().y),
        Vec2::new(strip_w, paper_rect.height()),
    );
    painter.rect_filled(
        strip.translate(Vec2::new(3.0, 3.0)),
        2.0,
        Color32::from_black_alpha(90),
    );
    painter.rect_filled(strip, 2.0, Color32::from_rgb(232, 230, 224));
    painter.rect_filled(paper_rect, 0.0, Color32::WHITE);

    // Content texture.
    let tex = match app.mode {
        ViewMode::Original => app.original_tex.as_ref(),
        ViewMode::Print => app.print_tex.as_ref(),
    };
    if let Some(tex) = tex {
        let base_uv = match app.mode {
            ViewMode::Original => Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            ViewMode::Print => {
                let head = app.head_width_dots() as f32;
                let off = app.paper_offset_dots() as f32;
                let w = app.paper_width_dots() as f32;
                Rect::from_min_max(Pos2::new(off / head, 0.0), Pos2::new((off + w) / head, 1.0))
            }
        };
        if let Some(placement) = preview_placement(
            paper_rect,
            zoom,
            app.rendered_height_dots,
            app.doc.canvas_height_dots,
            base_uv,
        ) {
            painter.image(tex.id(), placement.rect, placement.uv, Color32::WHITE);
        }
        // Otherwise the paper stays white: a texture rendered for a different
        // height must never be stretched over the new paper geometry.
    }

    // Dot grid (auto in print mode at >=400%).
    let grid_on = app.show_grid || (app.mode == ViewMode::Print && app.zoom >= 4.0);
    if grid_on && app.zoom >= 0.5 {
        draw_dot_grid(&painter, paper_rect, app.zoom, app.mode == ViewMode::Print);
    }

    // Canvas border and "no paper" margins.
    painter.rect_stroke(
        paper_rect,
        0.0,
        Stroke::new(1.0_f32, Color32::from_rgb(120, 120, 126)),
        egui::StrokeKind::Outside,
    );
    if strip_w > paper_rect.width() + 20.0 {
        let label = "нет печати";
        painter.text(
            Pos2::new(strip.left() + 6.0, strip.top() + 6.0),
            egui::Align2::LEFT_TOP,
            label,
            egui::FontId::proportional(10.0),
            Color32::from_gray(120),
        );
        painter.text(
            Pos2::new(strip.right() - 6.0, strip.top() + 6.0),
            egui::Align2::RIGHT_TOP,
            label,
            egui::FontId::proportional(10.0),
            Color32::from_gray(120),
        );
    }

    // Yellow outline for objects clipped by the paper area.
    let clipped_ids = app.clipped_object_ids();
    for obj in &app.doc.objects {
        if !obj.visible {
            continue;
        }
        if clipped_ids.contains(&obj.id) {
            let pts: Vec<Pos2> = rotated_rect(&obj.transform)
                .iter()
                .map(|p| to_screen(*p))
                .collect();
            painter.add(egui::Shape::closed_line(
                pts,
                Stroke::new(1.5_f32, Color32::from_rgb(255, 196, 70)),
            ));
        }
    }

    // Selection outlines.
    for id in &app.selection {
        if let Some(obj) = app.doc.object(*id) {
            let pts: Vec<Pos2> = rotated_rect(&obj.transform)
                .iter()
                .map(|p| to_screen(*p))
                .collect();
            painter.add(egui::Shape::closed_line(
                pts,
                Stroke::new(1.2_f32, Color32::from_rgb(90, 170, 255)),
            ));
        }
    }

    // Handles for the primary selection.
    if let Some(id) = app.primary_selection() {
        if let Some(obj) = app.doc.object(id) {
            if !obj.locked {
                let (cx, cy) = obj.transform.center();
                let center = to_screen(Pos2::new(cx, cy));
                let handles = handle_points(&obj.transform, to_screen, app.zoom);
                if let Some((_, rot)) = handles.iter().find(|(h, _)| *h == Handle::Rotate) {
                    painter.line_segment(
                        [center, *rot],
                        Stroke::new(1.0_f32, Color32::from_rgb(90, 170, 255)),
                    );
                }
                let warn = app
                    .min_text_warn_until
                    .map(|t| std::time::Instant::now() < t)
                    .unwrap_or(false);
                for (h, pos) in handles {
                    let color = if warn
                        && matches!(
                            h,
                            Handle::N
                                | Handle::S
                                | Handle::NW
                                | Handle::NE
                                | Handle::SW
                                | Handle::SE
                        ) {
                        Color32::from_rgb(255, 196, 70)
                    } else {
                        Color32::WHITE
                    };
                    let r = if h == Handle::Rotate { 4.5 } else { 4.0 };
                    painter.rect_filled(
                        Rect::from_center_size(pos, Vec2::splat(r * 2.0)),
                        1.0,
                        color,
                    );
                    painter.rect_stroke(
                        Rect::from_center_size(pos, Vec2::splat(r * 2.0)),
                        1.0,
                        Stroke::new(1.0_f32, Color32::from_rgb(30, 90, 160)),
                        egui::StrokeKind::Outside,
                    );
                }
            }
        }
    }

    // Marquee rectangle.
    if let Some(CanvasDrag::Marquee { start, current }) = &app.canvas_drag {
        let rect = Rect::from_two_pos(to_screen(*start), to_screen(*current));
        painter.rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(90, 170, 255, 28));
        painter.rect_stroke(
            rect,
            0.0,
            Stroke::new(1.0_f32, Color32::from_rgb(90, 170, 255)),
            egui::StrokeKind::Inside,
        );
    }

    // Permanent ruler guides (clipped to the view like the rest of the sheet).
    let guide_color = Color32::from_rgb(90, 200, 255);
    for guide in &app.doc.guides {
        let (a, b) = guide_segment(*guide, view, origin, zoom);
        painter.line_segment([a, b], Stroke::new(1.0_f32, guide_color));
    }

    // Snap guides.
    for (a, b) in snap_guides {
        painter.line_segment(
            [a, b],
            Stroke::new(1.0_f32, Color32::from_rgb(255, 120, 200)),
        );
    }

    // Canvas height handle indicator on hover.
    if let Some(p) = resp.hover_pos().filter(|p| view.contains(*p)) {
        if hit_guide(p, &app.doc.guides, origin, zoom, GUIDE_HIT_PX).is_none()
            && (p.y - paper_rect.bottom()).abs() <= 8.0
            && p.x >= paper_rect.left()
            && p.x <= paper_rect.right()
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
            painter.line_segment(
                [
                    Pos2::new(paper_rect.left(), paper_rect.bottom()),
                    Pos2::new(paper_rect.right(), paper_rect.bottom()),
                ],
                Stroke::new(2.0_f32, Color32::from_rgb(255, 196, 70)),
            );
        }
    }

    // Onboarding hint.
    if app.doc.objects.is_empty() {
        painter.text(
            paper_rect.center(),
            egui::Align2::CENTER_CENTER,
            "Перетащите картинку сюда или Ctrl+V",
            egui::FontId::proportional(15.0),
            Color32::from_gray(150),
        );
    }

    // Zoom badge.
    painter.text(
        Pos2::new(view.right() - 8.0, view.top() + 6.0),
        egui::Align2::RIGHT_TOP,
        format!("{:.0}%", app.zoom * 100.0),
        egui::FontId::monospace(11.0),
        Color32::from_gray(140),
    );

    draw_rulers(&root_painter, full, view, origin, app.zoom, app.dpi());

    // Markers and the live coordinate label sit above the ruler background.
    // A vertical guide is tagged on the TOP ruler at its x; a horizontal
    // guide on the LEFT ruler at its y.
    for guide in &app.doc.guides {
        match guide.axis {
            GuideAxis::Vertical => {
                let x = origin.x + guide.coord * zoom;
                if (full.left()..=full.right()).contains(&x) {
                    root_painter.rect_filled(
                        Rect::from_center_size(Pos2::new(x, view.top() - 3.0), Vec2::new(7.0, 6.0)),
                        1.0,
                        guide_color,
                    );
                }
            }
            GuideAxis::Horizontal => {
                let y = origin.y + guide.coord * zoom;
                if (full.top()..=full.bottom()).contains(&y) {
                    root_painter.rect_filled(
                        Rect::from_center_size(
                            Pos2::new(view.left() - 3.0, y),
                            Vec2::new(6.0, 7.0),
                        ),
                        1.0,
                        guide_color,
                    );
                }
            }
        }
    }
    if let Some(CanvasDrag::Guide { coord, last, .. }) = &app.canvas_drag {
        let size = Vec2::new(96.0, 20.0);
        let at = guide_label_anchor(*last, full, size);
        root_painter.rect_filled(
            Rect::from_min_size(at, size),
            3.0,
            Color32::from_rgba_unmultiplied(18, 19, 22, 230),
        );
        root_painter.text(
            at + Vec2::new(6.0, 3.0),
            egui::Align2::LEFT_TOP,
            format_guide_value(*coord, app.units, app.dpi()),
            egui::FontId::monospace(11.0),
            Color32::WHITE,
        );
    }
}

/// Decide what a wheel event does on the canvas, without egui.
///
/// `scroll_x`/`scroll_y` are egui's `smooth_scroll_delta` in screen pixels
/// (Shift+wheel and horizontal trackpad scrolling arrive in `x`);
/// `zoom_delta` is `InputState::zoom_delta()` (Ctrl/Cmd+wheel or pinch);
/// `zoom_key` says whether Ctrl/Cmd is held. egui diverts Ctrl/Cmd wheel
/// into `zoom_delta` and leaves `smooth_scroll_delta` at zero, so a manual
/// `exp()` zoom branch is neither needed nor reachable.
///
/// The returned delta is added to `app.pan` unchanged: egui defines the sign
/// of `smooth_scroll_delta` as the direction the viewed content should move,
/// and `app.pan` is exactly that content offset. Do not negate it.
fn wheel_pan_delta(
    scroll_x: f32,
    scroll_y: f32,
    zoom_delta: f32,
    zoom_key: bool,
) -> Option<(f32, f32)> {
    if zoom_key || zoom_delta != 1.0 {
        return None; // zoom wins: never pan while zooming
    }
    if scroll_x == 0.0 && scroll_y == 0.0 {
        return None;
    }
    Some((scroll_x, scroll_y))
}

fn zoom_around(
    app: &mut App,
    view: &Rect,
    origin: &Pos2,
    pointer: Pos2,
    factor: f32,
    cw: f32,
    ch: f32,
) {
    let old_zoom = app.zoom;
    let new_zoom = (old_zoom * factor).clamp(crate::state::ZOOM_MIN, crate::state::ZOOM_MAX);
    if (new_zoom - old_zoom).abs() < f32::EPSILON {
        return;
    }
    let canvas_point = Pos2::new(
        (pointer.x - origin.x) / old_zoom,
        (pointer.y - origin.y) / old_zoom,
    );
    let new_size = Vec2::new(cw * new_zoom, ch * new_zoom);
    let new_origin = Pos2::new(
        pointer.x - canvas_point.x * new_zoom,
        pointer.y - canvas_point.y * new_zoom,
    );
    app.pan = new_origin - (view.center() - new_size * 0.5);
    app.zoom = new_zoom;
}

/// Inclusive mm range of ticks visible in `[lo, hi]` on screen. `origin` is
/// the screen coordinate of canvas zero, `dpm` pixels per mm. Invalid scales
/// return an empty range so the caller's `while` loop stops immediately.
fn ruler_mm_range(origin: f32, dpm: f32, lo: f32, hi: f32, step_mm: f32) -> (f32, f32) {
    if !dpm.is_finite() || dpm <= 0.0 || !step_mm.is_finite() || step_mm <= 0.0 || hi < lo {
        return (f32::INFINITY, f32::NEG_INFINITY);
    }
    let first = ((lo - origin) / dpm / step_mm).floor() * step_mm;
    let last = (hi - origin) / dpm;
    (first, last)
}

fn draw_rulers(painter: &egui::Painter, full: Rect, view: Rect, origin: Pos2, zoom: f32, dpi: f32) {
    let bg = Color32::from_rgb(28, 29, 33);
    painter.rect_filled(
        Rect::from_min_max(full.min, Pos2::new(full.right(), view.top())),
        0.0,
        bg,
    );
    painter.rect_filled(
        Rect::from_min_max(
            Pos2::new(full.left(), view.top()),
            Pos2::new(view.left(), full.bottom()),
        ),
        0.0,
        bg,
    );
    let dpm = util::dots_per_mm(dpi) * zoom;
    let mut step_mm = 1.0f32;
    while step_mm * dpm < 44.0 {
        step_mm *= if step_mm < 5.0 { 5.0 } else { 2.0 };
    }
    let stroke = Stroke::new(1.0_f32, Color32::from_gray(90));
    let text_color = Color32::from_gray(150);

    // Top ruler ticks (x axis in canvas dots -> mm).
    let (mut mm, max_mm) = ruler_mm_range(origin.x, dpm, view.left(), view.right(), step_mm);
    while mm <= max_mm {
        let x = origin.x + mm * dpm;
        if x >= view.left() && x <= view.right() {
            painter.line_segment(
                [Pos2::new(x, view.top() - 5.0), Pos2::new(x, view.top())],
                stroke,
            );
            painter.text(
                Pos2::new(x + 2.0, full.top() + 2.0),
                egui::Align2::LEFT_TOP,
                format!("{mm:.0}"),
                egui::FontId::monospace(9.0),
                text_color,
            );
        }
        mm += step_mm;
    }
    // Left ruler ticks (y axis).
    let (mut mm, max_mm) = ruler_mm_range(origin.y, dpm, view.top(), view.bottom(), step_mm);
    while mm <= max_mm {
        let y = origin.y + mm * dpm;
        if y >= view.top() && y <= view.bottom() {
            painter.line_segment(
                [Pos2::new(view.left() - 5.0, y), Pos2::new(view.left(), y)],
                stroke,
            );
            painter.text(
                Pos2::new(full.left() + 2.0, y + 1.0),
                egui::Align2::LEFT_TOP,
                format!("{mm:.0}"),
                egui::FontId::monospace(9.0),
                text_color,
            );
        }
        mm += step_mm;
    }
    painter.line_segment(
        [Pos2::new(view.left(), view.top()), view.right_top()],
        Stroke::new(1.0_f32, Color32::from_gray(70)),
    );
    painter.line_segment(
        [Pos2::new(view.left(), view.top()), view.left_bottom()],
        Stroke::new(1.0_f32, Color32::from_gray(70)),
    );
}

fn draw_dot_grid(painter: &egui::Painter, rect: Rect, zoom: f32, dots: bool) {
    if !dots || zoom < 0.5 {
        return;
    }
    let color = Color32::from_rgba_unmultiplied(0, 0, 0, 70);
    let step = zoom;
    if step < 2.0 {
        return;
    }
    let cols = (rect.width() / step).floor() as usize;
    let rows = (rect.height() / step).floor() as usize;
    if cols.saturating_mul(rows) > 60_000 {
        return;
    }
    let radius = (step * 0.08).clamp(0.4, 1.2);
    for row in 0..=rows {
        for col in 0..=cols {
            let p = Pos2::new(
                rect.left() + col as f32 * step,
                rect.top() + row as f32 * step,
            );
            painter.circle_filled(p, radius, color);
        }
    }
}

struct ResizeResult {
    transform: Transform,
    clamped_min: bool,
}

fn resize_transform(
    original: &Transform,
    handle: Handle,
    delta_local: Vec2,
    is_text: bool,
    min_h: f32,
    keep_aspect: bool,
    // Module units `(cols, rows)` for a code; `None` for other objects.
    aspect: Option<Vec2>,
) -> ResizeResult {
    // Convert the pointer delta into the object's local axes.
    let rad = original.rotation_deg.to_radians();
    let (s, c) = rad.sin_cos();
    let dx = delta_local.x * c + delta_local.y * s;
    let dy = -delta_local.x * s + delta_local.y * c;

    let mut left = 0.0f32;
    let mut top = 0.0f32;
    let mut right = original.w;
    let mut bottom = original.h;
    let mut touched_h = false;

    match handle {
        Handle::W | Handle::NW | Handle::SW => left += dx,
        Handle::E | Handle::NE | Handle::SE => right += dx,
        _ => {}
    }
    match handle {
        Handle::N | Handle::NW | Handle::NE => {
            top += dy;
            touched_h = true;
        }
        Handle::S | Handle::SW | Handle::SE => {
            bottom += dy;
            touched_h = true;
        }
        _ => {}
    }

    // Text width-only handles: width changes block width, height is fixed.
    if is_text && matches!(handle, Handle::E | Handle::W) {
        top = 0.0;
        bottom = original.h;
        touched_h = false;
    }

    let mut w = (right - left).max(1.0);
    let mut h = (bottom - top).max(1.0);

    // Shift on a corner keeps the original aspect ratio (images/shapes).
    if keep_aspect
        && !is_text
        && matches!(handle, Handle::NW | Handle::NE | Handle::SE | Handle::SW)
        && original.w > 0.0
        && original.h > 0.0
    {
        let sx = w / original.w;
        let sy = h / original.h;
        let scale = if (sx - 1.0).abs() >= (sy - 1.0).abs() {
            sx
        } else {
            sy
        };
        w = (original.w * scale).max(1.0);
        h = (original.h * scale).max(1.0);
    }
    // Codes keep their module aspect regardless of the handle or Shift; the
    // anchor math below uses these final w/h values.
    if let Some(aspect) = aspect {
        if !is_text {
            let units_x = aspect.x.max(1.0);
            let units_y = aspect.y.max(1.0);
            // Take the step from the handle the user actually moved: using
            // max(w,h) would make inward drags on edge handles a no-op.
            let step = match handle {
                Handle::E | Handle::W => w / units_x,
                Handle::N | Handle::S => h / units_y,
                _ if original.w > 0.0 && original.h > 0.0 => {
                    let sx = w / original.w;
                    let sy = h / original.h;
                    let scale = if (sx - 1.0).abs() >= (sy - 1.0).abs() {
                        sx
                    } else {
                        sy
                    };
                    original.w * scale / units_x
                }
                _ => (w / units_x).max(h / units_y),
            };
            let step = step.max(1.0);
            w = step * units_x;
            h = step * units_y;
        }
    }

    let mut clamped_min = false;
    if is_text && touched_h && h < min_h {
        let scale = min_h / h;
        h = min_h;
        if matches!(handle, Handle::NE | Handle::NW | Handle::SE | Handle::SW) {
            w = (w * scale).max(1.0);
        }
        clamped_min = true;
    }

    // Anchor point (fixed opposite corner/edge) in local coordinates.
    let anchor_local = match handle {
        Handle::NW => Pos2::new(right, bottom),
        Handle::NE => Pos2::new(left, bottom),
        Handle::SE => Pos2::new(left, top),
        Handle::SW => Pos2::new(right, top),
        Handle::N => Pos2::new(left + (right - left) * 0.5, bottom),
        Handle::S => Pos2::new(left + (right - left) * 0.5, top),
        Handle::W => Pos2::new(right, top + (bottom - top) * 0.5),
        Handle::E => Pos2::new(left, top + (bottom - top) * 0.5),
        Handle::Rotate => Pos2::new(original.w * 0.5, original.h * 0.5),
    };

    // World position of the anchor before the resize.
    let (cx, cy) = original.center();
    let adx = anchor_local.x - original.w * 0.5;
    let ady = anchor_local.y - original.h * 0.5;
    let anchor_world = Pos2::new(cx + adx * c - ady * s, cy + adx * s + ady * c);

    // Anchor position inside the new local rect.
    let anchor_new_local = match handle {
        Handle::NW => Pos2::new(w, h),
        Handle::NE => Pos2::new(0.0, h),
        Handle::SE => Pos2::new(0.0, 0.0),
        Handle::SW => Pos2::new(w, 0.0),
        Handle::N => Pos2::new(w * 0.5, h),
        Handle::S => Pos2::new(w * 0.5, 0.0),
        Handle::W => Pos2::new(w, h * 0.5),
        Handle::E => Pos2::new(0.0, h * 0.5),
        Handle::Rotate => Pos2::new(w * 0.5, h * 0.5),
    };
    let ndx = anchor_new_local.x - w * 0.5;
    let ndy = anchor_new_local.y - h * 0.5;
    // New centre = anchor_world - R * (anchor_new_local - centre).
    let new_center = Pos2::new(
        anchor_world.x - (ndx * c - ndy * s),
        anchor_world.y - (ndx * s + ndy * c),
    );

    let transform = Transform {
        x: new_center.x - w * 0.5,
        y: new_center.y - h * 0.5,
        w,
        h,
        rotation_deg: original.rotation_deg,
        flip_h: original.flip_h,
        flip_v: original.flip_v,
    };
    ResizeResult {
        transform,
        clamped_min,
    }
}

/// Exposed for unit tests and panel-side numeric edits.
pub fn resize_preview(
    original: &Transform,
    handle: Handle,
    delta_local: Vec2,
    is_text: bool,
    min_h: f32,
    keep_aspect: bool,
    aspect: Option<Vec2>,
) -> Transform {
    resize_transform(
        original,
        handle,
        delta_local,
        is_text,
        min_h,
        keep_aspect,
        aspect,
    )
    .transform
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(x: f32, y: f32, w: f32, h: f32) -> Transform {
        Transform::new(x, y, w, h)
    }

    #[test]
    fn pixel_line_walks_whole_pixels_including_both_ends() {
        let line = pixel_line((0.0, 0.0), (3.0, 2.0));
        assert_eq!(line.first().map(|p| (p.x, p.y)), Some((0.0, 0.0)));
        assert_eq!(line.last().map(|p| (p.x, p.y)), Some((3.0, 2.0)));
        assert_eq!(line.len(), 4, "max(dx, dy) + 1 pixels");
        for pair in line.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            assert!((a.x - b.x).abs() <= 1.0 && (a.y - b.y).abs() <= 1.0);
            assert_ne!((a.x, a.y), (b.x, b.y));
        }
        // A vertical stroke is a straight run of pixels.
        let vertical = pixel_line((2.9, 1.2), (2.9, 4.9));
        assert_eq!(vertical.len(), 5, "rows 1 through 5 inclusive");
        assert!(vertical.iter().all(|p| p.x == 3.0));
    }

    #[test]
    fn pixel_stroke_shift_rewrites_a_straight_line() {
        let mut points = vec![PaintPoint { x: 0.0, y: 0.0 }, PaintPoint { x: 1.0, y: 3.0 }];
        extend_pixel_stroke(&mut points, (2.0, 2.0), (5.0, 2.0), true);
        assert_eq!(
            points.iter().map(|p| (p.x, p.y)).collect::<Vec<_>>(),
            vec![(2.0, 2.0), (3.0, 2.0), (4.0, 2.0), (5.0, 2.0)],
            "Shift must not collapse the stroke to the start pixel"
        );
        extend_pixel_stroke(&mut points, (2.0, 2.0), (5.0, 4.0), false);
        assert_eq!(points.last().map(|p| (p.x, p.y)), Some((5.0, 4.0)));
        assert!(points.len() > 4);
    }

    #[test]
    fn resize_nw_keeps_opposite_corner() {
        let orig = t(100.0, 100.0, 100.0, 100.0);
        let res = resize_transform(
            &orig,
            Handle::NW,
            Vec2::new(-20.0, -20.0),
            false,
            12.0,
            false,
            None,
        );
        assert!((res.transform.x - 80.0).abs() < 0.01);
        assert!((res.transform.y - 80.0).abs() < 0.01);
        assert!((res.transform.w - 120.0).abs() < 0.01);
        assert!((res.transform.h - 120.0).abs() < 0.01);
        // The SE corner stays put.
        assert!((res.transform.x + res.transform.w - 200.0).abs() < 0.01);
        assert!((res.transform.y + res.transform.h - 200.0).abs() < 0.01);
    }

    #[test]
    fn text_resize_clamps_min_height() {
        let orig = t(0.0, 0.0, 100.0, 20.0);
        let res = resize_transform(
            &orig,
            Handle::S,
            Vec2::new(0.0, -15.0),
            true,
            12.0,
            false,
            None,
        );
        assert!(res.clamped_min);
        assert!((res.transform.h - 12.0).abs() < 0.01);
        assert!((res.transform.w - 100.0).abs() < 0.01);
        assert!((res.transform.y - 0.0).abs() < 0.01);
    }

    #[test]
    fn text_width_handle_does_not_stretch_glyphs() {
        let orig = t(0.0, 0.0, 100.0, 20.0);
        let res = resize_transform(
            &orig,
            Handle::E,
            Vec2::new(30.0, 0.0),
            true,
            12.0,
            false,
            None,
        );
        assert!((res.transform.w - 130.0).abs() < 0.01);
        assert!((res.transform.h - 20.0).abs() < 0.01);
    }

    fn assert_delta(got: Option<(f32, f32)>, want: (f32, f32)) {
        let got = got.expect("expected a pan delta");
        assert!((got.0 - want.0).abs() < 1e-6, "x: {} != {}", got.0, want.0);
        assert!((got.1 - want.1).abs() < 1e-6, "y: {} != {}", got.1, want.1);
    }

    #[test]
    fn plain_vertical_wheel_pans_both_signs() {
        assert_delta(wheel_pan_delta(0.0, -40.0, 1.0, false), (0.0, -40.0));
        assert_delta(wheel_pan_delta(0.0, 40.0, 1.0, false), (0.0, 40.0));
    }

    #[test]
    fn horizontal_scroll_pans_x() {
        assert_delta(wheel_pan_delta(-24.0, 0.0, 1.0, false), (-24.0, 0.0));
        assert_delta(wheel_pan_delta(12.0, -8.0, 1.0, false), (12.0, -8.0));
    }

    #[test]
    fn ctrl_or_cmd_wheel_never_pans() {
        // Modifier guard works even with a stale non-zero smooth delta.
        assert_eq!(wheel_pan_delta(0.0, -40.0, 1.0, true), None);
        assert_eq!(wheel_pan_delta(0.0, -40.0, 1.005, true), None);
    }

    #[test]
    fn pinch_zoom_never_pans() {
        assert_eq!(wheel_pan_delta(0.0, -40.0, 1.1, false), None);
        assert_eq!(wheel_pan_delta(0.0, -40.0, 0.9, false), None);
    }

    #[test]
    fn no_scroll_is_noop() {
        assert_eq!(wheel_pan_delta(0.0, 0.0, 1.0, false), None);
    }

    fn paper_top(view_center_y: f32, pan_y: f32, height: f32, zoom: f32) -> f32 {
        view_center_y + pan_y - height * zoom * 0.5
    }

    #[test]
    fn height_change_keeps_paper_top_when_growing_or_shrinking() {
        let (center, zoom, old_h) = (500.0, 1.0, 1000u32);
        let top_before = paper_top(center, 0.0, old_h as f32, zoom);
        let pan = pan_y_keep_top(old_h, 1200, 0.0, zoom);
        assert_eq!(pan, 100.0);
        assert!((paper_top(center, pan, 1200.0, zoom) - top_before).abs() < 1e-3);
        let pan = pan_y_keep_top(old_h, 800, 0.0, zoom);
        assert_eq!(pan, -100.0);
        assert!((paper_top(center, pan, 800.0, zoom) - top_before).abs() < 1e-3);
    }

    #[test]
    fn height_pan_compensation_scales_with_zoom() {
        assert_eq!(pan_y_keep_top(1000, 1200, 0.0, 2.0), 200.0);
        assert_eq!(pan_y_keep_top(1000, 1000, 47.0, 2.0), 47.0);
    }

    #[test]
    fn clamp_keeps_shrunk_paper_in_view() {
        let view = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 600.0));
        let pan = Vec2::new(0.0, -2600.0);
        let old = Rect::from_center_size(view.center() + pan, Vec2::new(384.0, 4000.0));
        assert!(old.bottom() < view.top()); // fully above the viewport

        let size = Vec2::new(384.0, 1000.0);
        let clamped = clamp_pan_to_keep_paper_visible(view, pan, size, 24.0);
        let paper = Rect::from_center_size(view.center() + clamped, size);
        assert!(paper.bottom() > view.top() + 23.0);
        assert!(paper.top() < view.bottom() - 23.0);
    }

    #[test]
    fn clamp_leaves_a_visible_paper_untouched() {
        let view = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 600.0));
        let size = Vec2::new(384.0, 500.0);
        let pan = Vec2::new(100.0, -50.0);
        assert_eq!(clamp_pan_to_keep_paper_visible(view, pan, size, 24.0), pan);
    }

    #[test]
    fn preview_grow_keeps_one_dot_per_pixel() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(384.0, 1200.0));
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let p = preview_placement(rect, 1.0, 1000, 1200, uv).unwrap();
        assert!((p.rect.height() - 1000.0).abs() < 1e-3);
        assert_eq!(p.rect.min, rect.min);
        assert_eq!(p.uv, uv);
    }

    #[test]
    fn preview_shrink_crops_the_old_bottom_without_flipping() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(384.0, 1000.0));
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let p = preview_placement(rect, 1.0, 1200, 1000, uv).unwrap();
        assert_eq!(p.rect, rect);
        assert_eq!(p.uv.min.y, 0.0);
        assert!((p.uv.max.y - 1000.0 / 1200.0).abs() < 1e-6);
    }

    #[test]
    fn preview_grow_respects_zoom_and_shrink_preserves_print_u_range() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(384.0, 2400.0));
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let p = preview_placement(rect, 2.0, 1000, 1200, uv).unwrap();
        assert_eq!(p.rect.min, rect.min);
        assert!((p.rect.height() - 2000.0).abs() < 1e-3);
        assert_eq!(p.uv, uv);

        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(384.0, 1000.0));
        let print_uv = Rect::from_min_max(Pos2::new(0.1, 0.0), Pos2::new(0.9, 1.0));
        let p = preview_placement(rect, 1.0, 1200, 1000, print_uv).unwrap();
        assert_eq!(p.rect, rect);
        assert_eq!(p.uv.min, Pos2::new(0.1, 0.0));
        assert!((p.uv.max.x - 0.9).abs() < 1e-6);
        assert!((p.uv.max.y - 1000.0 / 1200.0).abs() < 1e-6);
    }

    #[test]
    fn preview_rejects_zero_zoom_or_zero_current_height() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(384.0, 1000.0));
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        assert_eq!(preview_placement(rect, 0.0, 1000, 1200, uv), None);
        assert_eq!(preview_placement(rect, 1.0, 1000, 0, uv), None);
    }

    #[test]
    fn preview_matched_height_preserves_print_uv_and_missing_metadata_hides() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(384.0, 1000.0));
        let print_uv = Rect::from_min_max(Pos2::new(0.1, 0.0), Pos2::new(0.9, 1.0));
        let p = preview_placement(rect, 1.5, 1000, 1000, print_uv).unwrap();
        assert_eq!(p.rect, rect);
        assert_eq!(p.uv, print_uv);
        assert_eq!(preview_placement(rect, 1.0, 0, 1000, print_uv), None);
    }

    #[test]
    fn ruler_range_starts_at_the_first_visible_mark() {
        assert_eq!(ruler_mm_range(0.0, 4.0, 100.0, 300.0, 10.0), (20.0, 75.0));
        assert_eq!(
            ruler_mm_range(500.0, 4.0, 100.0, 300.0, 10.0),
            (-100.0, -50.0)
        );
        assert_eq!(
            ruler_mm_range(-1000.0, 4.0, 100.0, 300.0, 10.0),
            (270.0, 325.0)
        );
    }

    #[test]
    fn ruler_range_is_empty_for_invalid_scale() {
        for range in [
            ruler_mm_range(0.0, 0.0, 0.0, 100.0, 10.0),
            ruler_mm_range(0.0, 4.0, 0.0, 100.0, 0.0),
            ruler_mm_range(0.0, 4.0, 100.0, 50.0, 10.0),
        ] {
            assert!(range.0 > range.1, "expected an empty range, got {range:?}");
        }
    }

    #[test]
    fn ruler_gutter_owns_the_top_left_corner() {
        let full = Rect::from_min_max(Pos2::ZERO, Pos2::new(600.0, 400.0));
        let view = Rect::from_min_max(Pos2::new(28.0, 22.0), Pos2::new(600.0, 400.0));
        assert_eq!(
            ruler_gutter(Pos2::new(10.0, 10.0), full, view),
            Some(GuideAxis::Horizontal)
        );
        assert_eq!(
            ruler_gutter(Pos2::new(10.0, 150.0), full, view),
            Some(GuideAxis::Vertical)
        );
        assert_eq!(ruler_gutter(Pos2::new(28.0, 22.0), full, view), None);
        assert_eq!(ruler_gutter(Pos2::new(-1.0, 10.0), full, view), None);
    }

    #[test]
    fn guide_from_gutter_uses_screen_strip_even_over_paper() {
        let full = Rect::from_min_max(Pos2::ZERO, Pos2::new(600.0, 400.0));
        let view = Rect::from_min_max(Pos2::new(28.0, 22.0), Pos2::new(600.0, 400.0));
        let origin = Pos2::new(100.0, 100.0);
        let h = guide_from_gutter(Pos2::new(300.0, 10.0), full, view, origin, 2.0).unwrap();
        assert_eq!(h.axis, GuideAxis::Horizontal);
        assert_eq!(h.coord, -45.0);
        let v = guide_from_gutter(Pos2::new(10.0, 150.0), full, view, origin, 2.0).unwrap();
        assert_eq!(v.axis, GuideAxis::Vertical);
        assert_eq!(v.coord, -45.0);

        // A zoomed paper may lie under the ruler; the strip still wins.
        let g = guide_from_gutter(
            Pos2::new(10.0, 10.0),
            full,
            view,
            Pos2::new(-40.0, -20.0),
            4.0,
        )
        .unwrap();
        assert_eq!(g.axis, GuideAxis::Horizontal);
        assert!((g.coord - 7.5).abs() < 1e-6);
        assert!(guide_from_gutter(Pos2::new(300.0, 100.0), full, view, origin, 2.0).is_none());
    }

    #[test]
    fn guide_hit_tests_pick_the_nearest_axis_and_marker_band() {
        let guides = [
            Guide {
                id: 1,
                axis: GuideAxis::Vertical,
                coord: 100.0,
            },
            Guide {
                id: 2,
                axis: GuideAxis::Vertical,
                coord: 106.0,
            },
            Guide {
                id: 3,
                axis: GuideAxis::Horizontal,
                coord: 50.0,
            },
            Guide {
                id: 4,
                axis: GuideAxis::Horizontal,
                coord: 10.0,
            },
            Guide {
                id: 5,
                axis: GuideAxis::Vertical,
                coord: 12.5,
            },
        ];
        let full = Rect::from_min_max(Pos2::ZERO, Pos2::new(600.0, 400.0));
        let view = Rect::from_min_max(Pos2::new(28.0, 22.0), Pos2::new(600.0, 400.0));
        let origin = Pos2::ZERO;
        assert_eq!(
            hit_guide(Pos2::new(203.0, 50.0), &guides, origin, 2.0, 8.0),
            Some(0)
        );
        assert_eq!(
            hit_guide(Pos2::new(208.0, 50.0), &guides, origin, 2.0, 8.0),
            Some(1)
        );
        assert_eq!(
            hit_guide(Pos2::new(230.0, 50.0), &guides, origin, 2.0, 8.0),
            None
        );
        assert_eq!(
            hit_guide(Pos2::new(500.0, 100.0), &guides, origin, 2.0, 8.0),
            Some(2)
        );
        assert_eq!(
            hit_guide(Pos2::new(100.0, 300.0), &guides, origin, 2.0, 8.0),
            None
        );
        // Vertical guides are tagged on the TOP ruler at their x:
        // (200, 19) is on V@100's screen x (100*2); (212, 19) is nearest V@106.
        assert_eq!(
            hit_guide_marker(
                Pos2::new(200.0, 19.0),
                &guides,
                full,
                view,
                origin,
                2.0,
                8.0
            ),
            Some(0)
        );
        assert_eq!(
            hit_guide_marker(
                Pos2::new(212.0, 19.0),
                &guides,
                full,
                view,
                origin,
                2.0,
                8.0
            ),
            Some(1)
        );
        // Horizontal guides are tagged on the LEFT ruler at their y:
        // (25, 100) is on H@50's screen y (50*2).
        assert_eq!(
            hit_guide_marker(
                Pos2::new(25.0, 100.0),
                &guides,
                full,
                view,
                origin,
                2.0,
                8.0
            ),
            Some(2)
        );
        // Corner: V@12.5's marker (x=25) sits above the left ruler's top;
        // it must still be grabbable from the top band.
        assert_eq!(
            hit_guide_marker(Pos2::new(25.0, 19.0), &guides, full, view, origin, 2.0, 8.0),
            Some(4)
        );
        // The left band no longer hits vertical guides.
        assert_eq!(
            hit_guide_marker(
                Pos2::new(25.0, 150.0),
                &guides,
                full,
                view,
                origin,
                2.0,
                8.0
            ),
            None
        );
        assert_eq!(
            hit_guide_marker(
                Pos2::new(203.0, 100.0),
                &guides,
                full,
                view,
                origin,
                2.0,
                8.0
            ),
            None
        );
    }

    #[test]
    fn guide_removal_prefers_ruler_strip_over_paper() {
        let full = Rect::from_min_max(Pos2::ZERO, Pos2::new(600.0, 400.0));
        let view = Rect::from_min_max(Pos2::new(28.0, 22.0), Pos2::new(600.0, 400.0));
        let paper = Rect::from_min_max(Pos2::ZERO, Pos2::new(600.0, 400.0));
        assert!(guide_drop_removes(
            Pos2::new(300.0, 10.0),
            full,
            view,
            paper
        ));
        assert!(guide_drop_removes(
            Pos2::new(10.0, 100.0),
            full,
            view,
            paper
        ));
        assert!(!guide_drop_removes(
            Pos2::new(300.0, 100.0),
            full,
            view,
            paper
        ));
        assert!(guide_drop_removes(
            Pos2::new(700.0, 100.0),
            full,
            view,
            paper
        ));
    }

    #[test]
    fn guide_label_is_fractional_and_screen_safe() {
        let dots = util::mm_to_dots(10.0, 203.0);
        assert_eq!(format_guide_value(dots, Units::Mm, 203.0), "10.00 мм");
        assert_eq!(format_guide_value(12.26, Units::Dots, 203.0), "12.3 px");
        let full = Rect::from_min_max(Pos2::ZERO, Pos2::new(50.0, 30.0));
        let at = guide_label_anchor(Pos2::new(45.0, 25.0), full, Vec2::new(96.0, 20.0));
        assert!(at.x >= full.left() && at.y >= full.top());
    }

    #[test]
    fn rotation_hit_test() {
        let mut t = t(0.0, 0.0, 100.0, 20.0);
        t.rotation_deg = 90.0;
        // Rotated 90° around (50,10): point (50, 50) is inside the long axis.
        assert!(t.contains_point(50.0, 50.0));
        assert!(!t.contains_point(10.0, 10.0));
    }

    #[test]
    fn code_corner_resize_is_square_without_shift() {
        let orig = t(10.0, 10.0, 90.0, 90.0);
        let got = resize_preview(
            &orig,
            Handle::SE,
            Vec2::new(30.0, 12.0),
            false,
            12.0,
            false,
            Some(Vec2::new(1.0, 1.0)),
        );
        assert!((got.w - got.h).abs() < 0.01);
        assert!(got.w > 90.0);
        // SE keeps the opposite corner fixed.
        assert!((got.x - 10.0).abs() < 0.01);
        assert!((got.y - 10.0).abs() < 0.01);
    }

    #[test]
    fn rectangular_code_resize_keeps_the_module_aspect_and_anchor() {
        // 8×18 modules + one quiet module on each axis, three dots per module.
        let aspect = Some(Vec2::new(20.0, 10.0));
        let orig = t(10.0, 10.0, 60.0, 30.0);
        let corner = resize_preview(
            &orig,
            Handle::SE,
            Vec2::new(30.0, 12.0),
            false,
            12.0,
            false,
            aspect,
        );
        assert!((corner.w - 90.0).abs() < 0.01);
        assert!((corner.h - 45.0).abs() < 0.01);
        assert!((corner.x - 10.0).abs() < 0.01);
        assert!((corner.y - 10.0).abs() < 0.01);

        let edge = resize_preview(
            &orig,
            Handle::E,
            Vec2::new(20.0, 0.0),
            false,
            12.0,
            false,
            aspect,
        );
        assert!((edge.w - 80.0).abs() < 0.01);
        assert!((edge.h - 40.0).abs() < 0.01);
        assert!((edge.x - 10.0).abs() < 0.01, "the left edge stays anchored");
    }

    #[test]
    fn code_edge_resize_keeps_square_and_anchor() {
        let orig = t(0.0, 0.0, 90.0, 90.0);
        let got = resize_preview(
            &orig,
            Handle::E,
            Vec2::new(30.0, 0.0),
            false,
            12.0,
            false,
            Some(Vec2::new(1.0, 1.0)),
        );
        assert!((got.w - 120.0).abs() < 0.01);
        assert!((got.h - 120.0).abs() < 0.01);
        assert!(got.x.abs() < 0.01, "the left edge must stay anchored");
    }

    #[test]
    fn code_edge_resize_can_shrink_and_keeps_the_anchor() {
        let orig = t(0.0, 0.0, 90.0, 90.0);
        let got = resize_preview(
            &orig,
            Handle::E,
            Vec2::new(-20.0, 0.0),
            false,
            12.0,
            false,
            Some(Vec2::new(1.0, 1.0)),
        );
        assert!((got.w - 70.0).abs() < 0.01);
        assert!((got.h - 70.0).abs() < 0.01);
        assert!(got.x.abs() < 0.01, "the left edge must stay anchored");

        let got = resize_preview(
            &orig,
            Handle::NW,
            Vec2::new(8.0, 0.0),
            false,
            12.0,
            false,
            Some(Vec2::new(1.0, 1.0)),
        );
        assert!((got.w - 82.0).abs() < 0.01);
        assert!((got.h - 82.0).abs() < 0.01);
        assert!(
            (got.x + got.w - 90.0).abs() < 0.01,
            "the SE corner must stay anchored"
        );
    }

    #[test]
    fn micro_qr_side_with_odd_module_total_stays_square() {
        // M3: 15 modules + 2 quiet modules = 17 units × 3 dots.
        let orig = t(0.0, 0.0, 51.0, 51.0);
        let grown = resize_preview(
            &orig,
            Handle::E,
            Vec2::new(9.0, 0.0),
            false,
            12.0,
            false,
            Some(Vec2::new(1.0, 1.0)),
        );
        assert!((grown.w - 60.0).abs() < 0.01);
        assert!((grown.h - 60.0).abs() < 0.01);
        let shrunk = resize_preview(
            &orig,
            Handle::S,
            Vec2::new(0.0, -12.0),
            false,
            12.0,
            false,
            Some(Vec2::new(1.0, 1.0)),
        );
        assert!((shrunk.w - 39.0).abs() < 0.01);
        assert!((shrunk.h - 39.0).abs() < 0.01);
    }
}
