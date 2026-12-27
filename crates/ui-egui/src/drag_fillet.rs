//! Fillet and chamfer by dragging, in Creative Mode: press on or near a body edge and drag across
//! it. Pulling the pointer out, away from the material, rounds the edge (Fillet); pushing it in,
//! into the material, cuts it flat (Chamfer). The direction is read along the bisector of the
//! edge's faces on screen ([`crate::canvas::edge_bisector`]) once the pointer has moved far
//! enough; the value then follows the distance dragged that way, in steps that suit the zoom
//! (hold Alt or Ctrl for a free value), and the release applies it. A press that goes along the
//! edge instead stays a box selection.
//!
//! In some views, the standard isometric one among them, the way out of the material shows along
//! the edge itself. There a drag square to the edge on screen counts instead ([`Square`]).
//!
//! To round or cut every edge of a face at once, select the face first and drag any one of its
//! edges: the selection goes into the window as it is, and a selected face stands for all its
//! edges. The same holds for several selected edges: dragging one of them takes them all.

use cad_values::Vec3;
use egui::{Pos2, Vec2};
use solidcraft_engine::Sel;
use solidcraft_engine::geom::prelude::*;

use crate::SolveApp;
use crate::dialogs::Kind;
use crate::viewport::{Hit, Proj};

/// Screen distance the pointer must travel before a press counts as a drag across the edge.
const START_PX: f32 = 6.0;
/// How far from square to the edge's bisector on screen, in degrees either way, a drag must be to
/// follow it (30 is within 60 degrees of the bisector).
const ACROSS_DEG: f64 = 30.0;
/// How far from square a drag must be to a [`Square`]'s direction: nearer to it than to the edge.
const SQUARE_DEG: f64 = 45.0;
/// The sine of the angle on screen between the way out and the edge below which a drag square to
/// the edge also counts, and below which the way out shows along the edge and says nothing.
const SHALLOW: f32 = std::f32::consts::FRAC_1_SQRT_2;
const PARALLEL: f32 = 0.14;
/// How far from the press, on screen, an edge may be and still be grabbed: the pick's own band
/// is narrow, and a face or a corner beside the edge would otherwise take the press.
const REACH_PX: [f32; 2] = [4.0, 9.0];
/// How much of a small face's size on screen the band of each of its edges may take, so that half
/// of it is left to pull the face ([`small_face`]).
const EDGE_SHARE: f32 = 0.25;

/// Dragging square to an edge on screen, where its way out of the material shows along it or
/// nearly so.
#[derive(Clone, Copy, Debug)]
struct Square {
    /// The unit screen direction that counts as out (Fillet); the other way is in (Chamfer).
    out: Vec2,
    /// The length one screen point stands for at the press.
    mm_per_px: f64,
    /// The way out shows along the edge, so only this direction can tell out from in.
    only: bool,
}

/// A press on an edge that may turn into a fillet or a chamfer.
#[derive(Clone, Debug)]
pub struct Gesture {
    press: Pos2,
    sel: Sel,
    /// The edge's point under the press, and the unit direction out of the material there.
    base: Vec3,
    out: Vec3,
    /// Where along `out` the press was: the value is measured from here.
    grab: f64,
    /// The edge's direction on screen at the press (its nearest segment), when it shows.
    along: Option<Vec2>,
    /// The direction square to the edge, in a view where a drag that way counts.
    square: Option<Square>,
    /// The drag started square to the edge: the value follows the screen distance that way.
    by_square: bool,
    /// The drag went in (Chamfer) rather than out (Fillet); set when it starts.
    push: bool,
    /// The window is open and follows the pointer.
    started: bool,
    /// The edge is part of the selection (one of its edges, or an edge of a selected face): the
    /// drag takes the whole selection rather than this edge alone.
    keep: bool,
    /// The token of the Fillet or Chamfer window this drag opened (`Dialog::gesture`), once
    /// started.
    window: u64,
}

#[derive(Debug, Default)]
pub struct State {
    gesture: Option<Gesture>,
}

/// A fillet or chamfer drag has started: the box selection stays out of it.
pub fn started(app: &SolveApp) -> bool {
    app.viewport.drag_fillet.gesture.as_ref().is_some_and(|g| g.started)
}

/// The edge at or near `at`: the hits there first, then a few points around it, nearest first.
fn edge_near(app: &SolveApp, proj: &Proj, at: Pos2) -> Option<(Hit, Sel)> {
    let edge_at = |p: Pos2| {
        let hits = crate::viewport::pick(app, proj, p);
        crate::viewport::candidates(app, &hits).into_iter().find(|(h, s)| matches!((h, s), (Hit::Edge { .. }, Sel::Edge { .. })))
    };
    edge_at(at).or_else(|| {
        REACH_PX.iter().find_map(|r| {
            (0..8).find_map(|k| {
                let a = k as f32 * std::f32::consts::FRAC_PI_4;
                edge_at(at + Vec2::angled(a) * *r)
            })
        })
    })
}

/// The face pressed at `at` when it is so small on screen that the bands of its edges cover it, and
/// the press is nearer its middle than any of them: the press is then the face's, to pull. `None`
/// for a larger face, close to an edge, or while an edge of the body is selected (the press is
/// then for that edge). Only sizes on screen are compared.
pub(crate) fn small_face(app: &SolveApp, proj: &Proj, at: Pos2, hits: &[Hit]) -> Option<(Hit, Sel)> {
    let (hit, sel) = crate::viewport::candidates(app, hits).into_iter().find(|(h, s)| matches!((h, s), (Hit::Face { .. }, Sel::Face { .. })))?;
    let Hit::Face { body, index, .. } = &hit else { return None };
    if app.session.selection.iter().any(|s| matches!(s, Sel::Edge { body: b, .. } if b == body)) {
        return None;
    }
    let st = crate::open_meshing::session_world(&app.session);
    let mesh = st.body(body)?.mesh();
    let mut seen = egui::Rect::NOTHING;
    let mut nearest = f32::INFINITY;
    for edge in mesh.face_edges(u32::try_from(*index).ok()?) {
        let line: Vec<Pos2> = mesh.edges.get(edge)?.iter().filter_map(|p| proj.to_screen(*p)).collect();
        for w in line.windows(2) {
            seen.extend_with(w[0]);
            seen.extend_with(w[1]);
            nearest = nearest.min(crate::viewport::seg_dist(at, w[0], w[1]));
        }
    }
    let room = seen.width().min(seen.height()) * EDGE_SHARE;
    (seen.is_positive() && room < REACH_PX[1] && nearest > room).then_some((hit, sel))
}

/// Note a press at `at` when Creative Mode is on and it is on or near a body edge. The edge wins
/// over a face pull from the same press.
pub fn press(app: &mut SolveApp, proj: &Proj, at: Pos2) {
    app.viewport.drag_fillet.gesture = None;
    if !crate::creative_mode::on(app) || app.dialog.is_some() {
        return;
    }
    if small_face(app, proj, at, &crate::viewport::pick(app, proj, at)).is_some() {
        return;
    }
    let Some((Hit::Edge { body, index, point, .. }, sel)) = edge_near(app, proj, at) else { return };
    let Some((sides, out)) = app.session.world_state().ok().and_then(|st| {
        let sides = crate::canvas::edge_sides(&st.body(&body)?.mesh(), index, point)?;
        let out = crate::canvas::edge_bisector(&sides)?;
        Some((sides, out))
    }) else {
        return;
    };
    let Some(grab) = crate::canvas::along(proj, at, point, out) else { return };
    let along = app.session.world_state().ok().and_then(|st| edge_on_screen(&st.body(&body)?.mesh(), index, proj, at));
    crate::drag_extrude::forget(app);
    let keep = in_selection(app, &body, index);
    let square = along.and_then(|edge| square_to(proj, at, point, out, edge, &sides));
    app.viewport.drag_fillet.gesture =
        Some(Gesture { press: at, sel, base: point, out, grab, along, square, by_square: false, push: false, started: false, keep, window: 0 });
}

/// The direction square to `edge` (its screen direction) that counts as out of the material, when
/// the way `out` shows close to the edge. Which side that is: the one the way out leans to; when
/// it leans to neither, the side away from the only face in view, on an outline edge; and between
/// two faces in view, up on screen, or right for an upright edge.
fn square_to(proj: &Proj, at: Pos2, base: Vec3, out: Vec3, edge: Vec2, sides: &[(Vec3, Vec3)]) -> Option<Square> {
    let mm_per_px = crate::gizmo::mm_per_px(proj, base).filter(|k| k.is_finite() && *k > 0.0)?;
    let on_screen = |d: Vec3| proj.to_screen(base).zip(proj.to_screen(base + d)).map(|(a, b)| b - a).filter(|v| v.length() > 1e-3);
    let square = edge.normalized().rot90();
    let lean = on_screen(out).map_or(0.0, |n| n.normalized().dot(square));
    if lean.abs() > SHALLOW {
        return None;
    }
    let only = lean.abs() < PARALLEL;
    let forward = if only {
        outline_side(proj, at, base, square, sides).unwrap_or(if square.y.abs() > 0.35 { square.y < 0.0 } else { square.x > 0.0 })
    } else {
        lean > 0.0
    };
    Some(Square { out: if forward { square } else { -square }, mm_per_px, only })
}

/// On an outline edge (one of its two faces in view), whether `square` points away from that face
/// on screen. `None` for any other edge.
fn outline_side(proj: &Proj, at: Pos2, base: Vec3, square: Vec2, sides: &[(Vec3, Vec3)]) -> Option<bool> {
    let (_, sight) = proj.ray(at);
    let [(n1, _), (n2, _)] = sides else { return None };
    let (d1, d2) = crate::canvas::edge_face_dirs(sides, base)?;
    let face = match (n1.dot(sight) < 0.0, n2.dot(sight) < 0.0) {
        (true, false) => d1,
        (false, true) => d2,
        _ => return None,
    };
    let into = proj.to_screen(base + face)? - proj.to_screen(base)?;
    let side = into.dot(square);
    (side.abs() > 1e-3).then_some(side < 0.0)
}

/// The screen direction of edge `index`'s segment nearest the press at `at`.
fn edge_on_screen(m: &solidcraft_engine::geom::Mesh, index: usize, proj: &Proj, at: Pos2) -> Option<Vec2> {
    let line: Vec<Pos2> = m.edges.get(index)?.iter().filter_map(|p| proj.to_screen(*p)).collect();
    line.windows(2)
        .map(|w| (w[0], w[1]))
        .filter(|(a, b)| (*b - *a).length() > 1e-3)
        .min_by(|x, y| crate::viewport::seg_dist(at, x.0, x.1).total_cmp(&crate::viewport::seg_dist(at, y.0, y.1)))
        .map(|(a, b)| b - a)
}

/// Whether edge `index` of `body` is selected, or lies on a selected face, while the selection is
/// only edges and faces (anything else would not go into a fillet).
fn in_selection(app: &SolveApp, body: &str, index: usize) -> bool {
    let sel = &app.session.selection;
    if sel.is_empty() || !sel.iter().all(|x| matches!(x, Sel::Edge { .. } | Sel::Face { .. })) {
        return false;
    }
    let st = crate::open_meshing::session_world(&app.session);
    sel.iter().any(|x| match x {
        Sel::Edge { body: b, index: i, .. } => b == body && *i == index,
        Sel::Face { body: b, index: f, .. } => {
            b == body && st.body(b).is_some_and(|bd| bd.mesh().face_edges(u32::try_from(*f).unwrap_or(u32::MAX)).into_iter().any(|e| e == index))
        }
        _ => false,
    })
}

/// Whether the move from the press to `p` crosses the edge on screen, and if so whether it goes
/// in (a push) or out (a pull), and whether it does so square to the edge ([`Square`]) rather than
/// along the way out of the material.
fn crossing(proj: &Proj, g: &Gesture, p: Pos2) -> Option<(bool, bool)> {
    let delta = p - g.press;
    if delta.length() < START_PX {
        return None;
    }
    // The angle on screen between a direction and the drag, and how far that is from square: the
    // further, the closer the drag follows the direction, one way or the other.
    let angle = |d: egui::Vec2| solidcraft_kernel::angle_between_deg([d.x.into(), d.y.into(), 0.0], [delta.x.into(), delta.y.into(), 0.0]);
    let from_square = |a: f64| (90.0 - a).abs();
    let n = proj.to_screen(g.base).zip(proj.to_screen(g.base + g.out)).map(|(a, b)| b - a).filter(|n| n.length() > 1e-3);
    // A drag that follows the edge more than it crosses it is a box selection.
    let bisector = n.filter(|_| !g.square.is_some_and(|s| s.only)).and_then(|n| {
        let turn = angle(n);
        let across = from_square(turn);
        let along_edge = g.along.is_some_and(|d| from_square(angle(d)) >= across);
        (!along_edge && across > ACROSS_DEG).then_some((turn > 90.0, false))
    });
    bisector.or_else(|| {
        let turn = angle(g.square?.out);
        (from_square(turn) > SQUARE_DEG).then_some((turn > 90.0, true))
    })
}

/// Note a press at `from` and tell whether the move to `to` drags the edge it is on. A press that
/// does not is dropped.
pub(crate) fn takes(app: &mut SolveApp, proj: &Proj, from: Pos2, to: Pos2) -> bool {
    press(app, proj, from);
    let yes = app.viewport.drag_fillet.gesture.as_ref().is_some_and(|g| crossing(proj, g, to).is_some());
    if !yes {
        app.viewport.drag_fillet.gesture = None;
    }
    yes
}

/// Leave an edge drag under way: its window closes and the model is as it was before the press.
pub(crate) fn cancel(app: &mut SolveApp) {
    let Some(g) = app.viewport.drag_fillet.gesture.take() else { return };
    if g.started && crate::drag_extrude::owns(app, g.window) {
        crate::dialogs::cancel(app);
    }
}

/// The pointer is at `p` with the button down.
pub fn to(app: &mut SolveApp, proj: &Proj, p: Pos2) {
    let Some(mut g) = app.viewport.drag_fillet.gesture.clone() else { return };
    // The window it opened is gone (closed, or replaced by another one): the drag is over.
    if g.started && !crate::drag_extrude::owns(app, g.window) {
        app.viewport.drag_fillet.gesture = None;
        return;
    }
    if !g.started {
        if app.dialog.is_some() || crate::drag_extrude::started(app) {
            return;
        }
        let Some((push, by_square)) = crossing(proj, &g, p) else { return };
        if !g.keep {
            crate::viewport::select(app, Some(g.sel.clone()), false, false);
        }
        app.start(if push { "solid.chamfer" } else { "solid.fillet" });
        if !matches!(app.dialog.as_ref().map(|d| &d.kind), Some(Kind::Fillet { chamfer, .. }) if *chamfer == push) {
            app.viewport.drag_fillet.gesture = None;
            return;
        }
        g.push = push;
        g.by_square = by_square;
        g.started = true;
        g.window = crate::drag_extrude::token();
        if let Some(d) = app.dialog.as_mut() {
            d.gesture = Some(g.window);
        }
    }
    // How far out the pointer has gone since the press.
    let square = g.square.filter(|_| g.by_square);
    let gone = match square {
        Some(s) => Some(f64::from((p - g.press).dot(s.out)) * s.mm_per_px),
        None => crate::canvas::along(proj, p, g.base, g.out).map(|v| v - g.grab),
    };
    let Some(gone) = gone else {
        app.viewport.drag_fillet.gesture = Some(g);
        return;
    };
    let viewport_px = f64::from(proj.rect.height().max(1.0)) * f64::from(app.viewport.pixels_per_point());
    let grid_ctx = crate::prefs::grid_draw_context(&app.preferences, &app.session.doc.units, viewport_px);
    let step = crate::canvas::snap_step(app.cam.half_height(), grid_ctx);
    let free = crate::tool_modifiers::manipulator_free();
    let travelled = if g.push { -gone } else { gone }.max(0.0);
    let value = if free { travelled } else { (travelled / step).round() * step };
    // A fillet or chamfer needs some size: the smallest step keeps the window valid until the
    // pointer moves on.
    let value = if value > 0.0 { value } else { step };
    app.viewport.drag_fillet.gesture = Some(g);
    let text = if free {
        crate::canvas::format_len(&app.session.doc, value)
    } else {
        crate::canvas::format_len_drag(&app.session.doc, value, step, app.preferences.length_decimals)
    };
    if let Some(Kind::Fillet { radius, .. }) = app.dialog.as_mut().map(|d| &mut d.kind) {
        *radius = text;
    }
}

/// The button is up: the release applies the fillet or chamfer as OK would. `release` is where
/// the pointer was let go, when it is known: a drag already under way takes it first, so the
/// last movement counts (a press let go in the same frame starts nothing).
pub fn end(app: &mut SolveApp, release: Option<(&Proj, Pos2)>) {
    if let Some((proj, p)) = release
        && started(app)
    {
        to(app, proj, p);
    }
    let Some(g) = app.viewport.drag_fillet.gesture.take().filter(|g| g.started) else { return };
    if crate::drag_extrude::owns(app, g.window)
        && let Some(d) = app.dialog.as_mut().filter(|d| matches!(d.kind, Kind::Fillet { .. }))
    {
        d.confirm = true;
    }
}
