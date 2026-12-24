//! Creative Mode's choice of tool from what is picked in the view:
//!
//! - A click on the face that is the whole selection takes its body, and one on the curve that is
//!   the whole selection opens its sketch ([`click_again`]). The first click stays the face's or
//!   the curve's own.
//! - Selected bodies show Move's triad with no window open ([`triad`], [`show`]). A drag on it
//!   starts Move and carries on in it, and a click on one of its handles opens Move on that value.
//! - A pick that leaves profiles and one axis selected opens Revolve, and one that leaves a face
//!   and one axis opens Transform Face turning about it ([`after_pick`]).
//!
//! Every action is the ordinary command: nothing here changes the model by itself.

use std::cell::RefCell;

use solidcraft_engine::Sel;

use crate::SolveApp;
use crate::creative_tools::Key;
use crate::dialogs::{Dialog, Kind};
use crate::gizmo::{self, Triad};
use crate::viewport::Proj;

/// Nothing else is using the view: Creative Mode, outside sketches, with no tool, window or menu.
fn idle(app: &SolveApp) -> bool {
    crate::creative_mode::on(app)
        && !crate::render_workspace::active(app)
        && !app.session.assembling()
        && app.session.active_sketch.is_none()
        && app.tool.is_none()
        && app.dialog.is_none()
        && app.applying.is_none()
        && app.viewport.context_menu.is_none()
}

/// Select the whole of `body`, whose triad then shows.
pub(crate) fn take_body(app: &mut SolveApp, body: &str) -> bool {
    let whole = Sel::Body { name: body.to_string() };
    crate::viewport::select(app, Some(whole.clone()), false, false);
    crate::feature_dims::clicked(app, Some(&whole), None);
    app.session.selection.as_slice() == [whole]
}

/// A plain click on `sel`. When it is all that is selected already, take the next thing up: a
/// face's body, a curve's sketch. False (nothing done) for any other click.
pub(crate) fn click_again(app: &mut SolveApp, sel: Option<&Sel>) -> bool {
    if !idle(app) {
        return false;
    }
    let Some(sel @ (Sel::Face { .. } | Sel::ExternalSketchCurve { .. })) = sel else { return false };
    // One click can select several pieces: a cylinder is two faces.
    let clicked = crate::viewport::picked_selection(&app.session, sel);
    let now = &app.session.selection;
    if now.is_empty() || now.len() != clicked.len() || !clicked.iter().all(|x| now.iter().any(|y| crate::selection::same_item(x, y))) {
        return false;
    }
    match sel {
        // A weld bead is drawn as a body but is none.
        Sel::Face { body, .. } => app.session.weld_of_body(body).is_none() && take_body(app, body),
        Sel::ExternalSketchCurve { sketch, id } => {
            app.edit_sketch(*sketch);
            if app.session.active_sketch != Some(*sketch) {
                return false;
            }
            crate::viewport::select(app, Some(crate::selection::curve_pick(id, *sketch, Some(*sketch))), false, false);
            true
        }
        _ => false,
    }
}

/// What a pick that added to the selection asks for.
#[derive(Clone, Debug, PartialEq)]
enum Pair {
    /// Profiles and the axis to revolve them about.
    Revolve(Sel),
    /// A face and the axis to turn it about.
    Turn(Sel),
}

/// `sel` as an axis pick: an axis, or a straight curve of a finished sketch. A body's edge is not
/// one here: with a face it is what a fillet takes.
fn as_axis(app: &SolveApp, sel: &Sel) -> Option<Sel> {
    let axis = match sel {
        Sel::Axis { .. } => sel.clone(),
        Sel::ExternalSketchCurve { sketch, id } => crate::selection::curve_pick(id, *sketch, None),
        _ => return None,
    };
    crate::dialogs::picked_axis(app, &axis).map(|_| axis)
}

fn pair(app: &SolveApp) -> Option<Pair> {
    let mut axis = None;
    let mut rest = Vec::new();
    for sel in &app.session.selection {
        match as_axis(app, sel) {
            Some(a) if axis.is_none() => axis = Some(a),
            Some(_) => return None,
            None => rest.push(sel),
        }
    }
    let axis = axis?;
    // A line of another sketch is a path for Sweep as often as an axis: the pill offers both.
    let same_sketch = |of: u64| !matches!(&axis, Sel::SketchCurve { sketch: Some(s), .. } if *s != of);
    match rest.as_slice() {
        [Sel::Face { .. }] => Some(Pair::Turn(axis)),
        [_, ..] if rest.iter().all(|x| matches!(x, Sel::Profile { sketch, .. } if same_sketch(*sketch))) => Some(Pair::Revolve(axis)),
        _ => None,
    }
}

/// After a click that added to the selection: open the tool the selection now stands for.
pub(crate) fn after_pick(app: &mut SolveApp) {
    if !idle(app) {
        return;
    }
    match pair(app) {
        Some(Pair::Revolve(axis)) => {
            app.start("solid.revolve");
            if let Some(d) = app.dialog.as_mut().filter(|d| matches!(d.kind, Kind::Revolve { .. }))
                && let Some(input) = d.inputs.get_mut(1)
            {
                input.items = vec![axis];
            }
        }
        Some(Pair::Turn(axis)) => {
            let Some((at, dir)) = crate::dialogs::picked_axis(app, &axis) else { return };
            app.start("solid.transform_face");
            if let Some(d) = app.dialog.as_mut() {
                crate::dialogs::transform_face::turn_about(d, at, dir);
            }
        }
        None => {}
    }
}

/// Where Move's triad stands on the selected bodies while no window is open, worked out once per
/// selection and model.
pub(crate) fn triad(app: &SolveApp) -> Option<Triad> {
    thread_local! {
        static CACHE: RefCell<Option<(Key, Option<Triad>)>> = const { RefCell::new(None) };
    }
    let selection = &app.session.selection;
    if selection.is_empty() || !idle(app) || !selection.iter().all(|s| matches!(s, Sel::Body { .. })) {
        return None;
    }
    let key = Key::of(app);
    if let Some(known) = CACHE.with_borrow(|c| c.as_ref().filter(|(k, _)| *k == key).map(|(_, t)| *t)) {
        return known;
    }
    let found = Dialog::for_command(app, "solid.move").and_then(|d| crate::dialogs_move::triad(app, &d));
    CACHE.with_borrow_mut(|c| *c = Some((key, found)));
    found
}

/// Whether a press at `p` takes a handle of the triad shown with no window open.
pub(crate) fn owns_pointer(app: &SolveApp, proj: &Proj, p: egui::Pos2) -> bool {
    triad(app).is_some_and(|t| gizmo::contains_pointer(proj, &t, p))
}

/// The screen region of the triad shown with no window open.
pub(crate) fn region(app: &SolveApp, proj: &Proj) -> Option<egui::Rect> {
    gizmo::handles_region(proj, &triad(app)?)
}

/// What the triad was used for this frame.
pub(crate) enum Used {
    Dragged(gizmo::Drag),
    Clicked(gizmo::Handle),
}

/// Draw the triad on the selected bodies while no window is open. A drag or a click on a handle
/// starts Move, which the caller hands it to: the triad there has the same `id`, so the drag goes
/// on in the window.
pub(crate) fn show(app: &mut SolveApp, ui: &mut egui::Ui, painter: &egui::Painter, proj: &Proj, id: egui::Id, step: f64) -> Option<Used> {
    let t = triad(app)?;
    let used = match gizmo::show(ui, painter, proj, id, &t, step) {
        Some(g) => Used::Dragged(g),
        None => Used::Clicked(gizmo::take_click(ui, id)?),
    };
    app.start("solid.move");
    if app.dialog.as_ref().is_some_and(|d| matches!(d.kind, Kind::Move { .. })) {
        return Some(used);
    }
    gizmo::cancel(ui.ctx(), id);
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::Harness;
    use cad_values::Vec3;
    use serde_json::{Value, json};
    use solidcraft_engine::geom::prelude::*;

    /// Creative Mode with a 20 x 20 x 10 box at the origin, seen from above at an angle.
    fn boxed() -> Harness {
        let mut h = Harness::new();
        h.app.preferences.creative_mode = true;
        h.app.run("solid.box", json!({"length": 20, "width": 20, "height": 10, "corner": [0, 0, 0]})).unwrap();
        look(&mut h);
        h
    }

    fn look(h: &mut Harness) {
        h.step(&json!({"call": "ui.view", "params": {"view": "iso"}})).unwrap();
        h.step(&json!({"call": "ui.view", "params": {"view": "fit"}})).unwrap();
        h.settle();
    }

    fn click(h: &mut Harness, at: Value, add: bool) {
        h.step(&json!({"click": at, "shift": add})).unwrap();
        h.frames(4);
        // The next click is one of its own, not the second of a double-click.
        h.frames(40);
    }

    fn body1() -> Vec<Sel> {
        vec![Sel::Body { name: "Body1".into() }]
    }

    fn bounds(h: &Harness, body: &str) -> (Vec3, Vec3) {
        let st = h.app.session.world_state().unwrap();
        let b = st.body(body).unwrap().mesh().bounds();
        (b.min, b.max)
    }

    /// A finished sketch on XY: a 10 x 10 rectangle from (10, 0) and an upright line at x = 0. Its
    /// id and the line's.
    fn profile_and_line(h: &mut Harness) -> (u64, String) {
        let sketch = h.app.run("sketch.create", json!({"plane": "XY"})).unwrap()["sketch"].as_u64().unwrap();
        h.app.run("sketch.rectangle.two_point", json!({"p0": [10, 0], "p1": [20, 10]})).unwrap();
        h.app.run("sketch.line", json!({"points": [[0, 0], [0, 10]]})).unwrap();
        let line = {
            let st = h.app.session.world_state().unwrap();
            st.sketch(sketch).unwrap().sketch.curves.last().unwrap().id.clone()
        };
        h.app.run("sketch.finish", json!({})).unwrap();
        h.app.run("select.clear", json!({})).unwrap();
        h.step(&json!({"call": "ui.view", "params": {"view": "top"}})).unwrap();
        h.step(&json!({"call": "ui.view", "params": {"view": "fit"}})).unwrap();
        h.settle();
        (sketch, line)
    }

    #[test]
    fn a_second_click_on_the_selected_face_takes_the_body_and_a_third_the_face_again() {
        let mut h = boxed();
        let at = json!({"world": [4, 4, 10]});
        click(&mut h, at.clone(), false);
        assert!(matches!(h.app.session.selection.as_slice(), [Sel::Face { .. }]), "{:?}", h.app.session.selection);
        assert!(triad(&h.app).is_none(), "a face has its own arrow");
        // Anywhere on the same face, not only at the same spot.
        click(&mut h, json!({"world": [16, 5, 10]}), false);
        assert_eq!(h.app.session.selection, body1());
        assert!(triad(&h.app).is_some() && h.app.dialog.is_none());
        click(&mut h, at, false);
        assert!(matches!(h.app.session.selection.as_slice(), [Sel::Face { .. }]), "{:?}", h.app.session.selection);
    }

    #[test]
    fn a_click_on_another_face_takes_that_face() {
        let mut h = boxed();
        click(&mut h, json!({"world": [4, 4, 10]}), false);
        let top = h.app.session.selection.clone();
        let side = if h.app.cam.eye().x > 10.0 { json!([20, 10, 5]) } else { json!([0, 10, 5]) };
        click(&mut h, json!({ "world": side }), false);
        assert!(matches!(h.app.session.selection.as_slice(), [Sel::Face { .. }]) && h.app.session.selection != top);
    }

    #[test]
    fn without_creative_mode_a_second_click_takes_no_body_and_shows_no_triad() {
        let mut h = boxed();
        h.app.preferences.creative_mode = false;
        click(&mut h, json!({"world": [4, 4, 10]}), false);
        click(&mut h, json!({"world": [16, 5, 10]}), false);
        assert!(matches!(h.app.session.selection.as_slice(), [Sel::Face { .. }]), "{:?}", h.app.session.selection);
        h.app.run("select.set", json!({"items": [{"type": "body", "name": "Body1"}]})).unwrap();
        assert!(triad(&h.app).is_none());
    }

    #[test]
    fn dragging_the_triad_of_a_selected_body_moves_it_and_it_can_be_dragged_again() {
        let mut h = boxed();
        h.app.run("select.set", json!({"items": [{"type": "body", "name": "Body1"}]})).unwrap();
        h.frames(3);
        let features = h.app.session.doc.features.len();
        for time in 1..=2 {
            let before = bounds(&h, "Body1").0;
            h.step(&json!({"drag": [{"gizmo": "x"}, {"gizmo": "x", "by": [10.0, 0.0, 0.0]}]})).unwrap();
            h.frames(6);
            h.settle();
            assert!(h.app.dialog.is_none(), "{time}: the release applied the move");
            assert_eq!(h.app.session.doc.features.len(), features + time);
            let by = bounds(&h, "Body1").0 - before;
            assert!((by.x - 10.0).abs() < 1.0 && by.y.abs() < 1e-9 && by.z.abs() < 1e-9, "{time}: {by:?}");
            assert_eq!(h.app.session.selection, body1(), "{time}: still picked up");
        }
    }

    #[test]
    fn a_click_on_a_handle_opens_move_and_keeps_the_body() {
        let mut h = boxed();
        h.app.run("select.set", json!({"items": [{"type": "body", "name": "Body1"}]})).unwrap();
        h.frames(3);
        h.step(&json!({"click": {"handle": "move_z"}})).unwrap();
        h.frames(3);
        let Some(d) = h.app.dialog.as_ref() else { panic!("Move opened") };
        assert!(matches!(d.kind, Kind::Move { .. }));
        assert_eq!(d.inputs[0].items, body1());
        assert_eq!(crate::dialogs_move::value_field(d), 2, "the box shows Z");
    }

    #[test]
    fn a_second_click_on_a_finished_sketchs_line_opens_the_sketch() {
        let mut h = Harness::new();
        h.app.preferences.creative_mode = true;
        let (sketch, line) = profile_and_line(&mut h);
        let at = json!({"world": [0, 3, 0]});
        click(&mut h, at.clone(), false);
        assert_eq!(h.app.session.selection, vec![Sel::ExternalSketchCurve { sketch, id: line.clone() }]);
        let first = crate::creative_mode::pill_items(&h.app).into_iter().next().map(|i| i.id);
        assert_eq!(first.as_deref(), Some("ui.editSketch"));
        click(&mut h, at, false);
        assert_eq!(h.app.session.active_sketch, Some(sketch));
        assert_eq!(h.app.session.selection, vec![Sel::SketchCurve { id: line, sketch: None }]);
    }

    #[test]
    fn a_profile_then_a_line_of_its_sketch_opens_revolve_and_an_empty_click_finishes_it() {
        let mut h = Harness::new();
        h.app.preferences.creative_mode = true;
        let (sketch, line) = profile_and_line(&mut h);
        click(&mut h, json!({"world": [15, 5, 0]}), false);
        assert!(h.app.dialog.is_none());
        click(&mut h, json!({"world": [0, 3, 0]}), true);
        let Some(d) = h.app.dialog.as_ref() else { panic!("Revolve opened: {:?}", h.app.session.selection) };
        assert!(matches!(d.kind, Kind::Revolve { .. }), "{:?}", d.kind);
        assert!(matches!(d.inputs[0].items.as_slice(), [Sel::Profile { sketch: s, .. }] if *s == sketch), "{:?}", d.inputs[0].items);
        assert_eq!(d.inputs[1].items, vec![Sel::SketchCurve { id: line, sketch: Some(sketch) }]);
        // Just below the preview, inside the view and clear of the panels.
        click(&mut h, json!({"world": [4, -1, 0]}), false);
        h.settle();
        assert!(h.app.dialog.is_none(), "the click on empty space finished it: {:?}", h.app.dialog.as_ref().map(|d| &d.error));
        let st = h.app.session.world_state().unwrap();
        // A 10 x 10 square whose middle is 15 mm from the axis (Pappus).
        let volume = solidcraft_engine::doc::kernel::measure(&st.bodies[0].body).unwrap().volume;
        assert!((volume - 3000.0 * std::f64::consts::PI).abs() < 1.0, "{volume}");
    }

    #[test]
    fn an_empty_click_does_not_finish_a_window_that_lacks_a_pick_or_without_creative_mode() {
        for creative in [true, false] {
            let mut h = Harness::new();
            h.app.preferences.creative_mode = creative;
            profile_and_line(&mut h);
            click(&mut h, json!({"world": [15, 5, 0]}), false);
            h.app.start(if creative { "solid.revolve" } else { "solid.extrude" });
            h.frames(3);
            click(&mut h, json!({"world": [4, -1, 0]}), false);
            assert!(h.app.dialog.is_some(), "creative {creative}: the window stays");
            assert!(h.app.session.world_state().unwrap().bodies.is_empty(), "creative {creative}");
        }
    }

    #[test]
    fn a_face_then_a_line_turns_the_face_about_the_line() {
        let mut h = boxed();
        // A line along the top's edge at y = 0, in a sketch of its own.
        let sketch = h.app.run("sketch.create", json!({"plane": {"origin": [0, 0, 10], "x_dir": [1, 0, 0], "y_dir": [0, 1, 0]}})).unwrap()["sketch"]
            .as_u64()
            .unwrap();
        h.app.run("sketch.line", json!({"points": [[0, 0], [20, 0]]})).unwrap();
        let line = h.app.session.world_state().unwrap().sketch(sketch).unwrap().sketch.curves.last().unwrap().id.clone();
        h.app.run("sketch.finish", json!({})).unwrap();
        h.app
            .run(
                "select.set",
                json!({"items": [{"type": "face", "body": "Body1", "point": [10, 10, 10]}, {"type": "external_sketch_curve", "sketch": sketch, "id": line}]}),
            )
            .unwrap();
        after_pick(&mut h.app);
        h.frames(3);
        let d = h.app.dialog.as_ref().expect("Transform Face opened");
        assert!(matches!(d.kind, Kind::TransformFace { .. }), "{:?}", d.kind);
        let t = crate::dialogs::transform_face::triad(&h.app, d).expect("a ring");
        assert!(!t.translate && t.rings == [false, false, true], "{t:?}");
        assert!(t.center.dist(Vec3::new(10.0, 0.0, 10.0)) < 1e-9, "on the line, level with the pick: {t:?}");
        let along = t.frame[2].x;
        let turn = |app: &mut SolveApp, degrees: f64, started, done| {
            let mut d = app.dialog.take().unwrap();
            let change = gizmo::Change::Rotate { axis: 2, angle: degrees.to_radians() * along.signum() };
            crate::dialogs::transform_face::drag(
                app,
                &mut d,
                gizmo::Drag { handle: gizmo::Handle::Ring(2), change, started, done },
                solidcraft_engine::view::GridDrawContext::default(),
            );
            app.dialog = Some(d);
        };
        turn(&mut h.app, 10.0, true, false);
        turn(&mut h.app, 30.0, false, true);
        h.frames(6);
        h.settle();
        assert!(h.app.dialog.is_none(), "the release applied it: {:?}", h.app.dialog.as_ref().map(|d| &d.error));
        let (min, max) = bounds(&h, "Body1");
        let top = 10.0 + 20.0 * 30f64.to_radians().tan();
        assert!(min.z.abs() < 1e-6 && (max.z - top).abs() < 1e-5, "the edge on the line stays, the far one rises: {max:?}");
    }

    #[test]
    fn a_face_and_a_body_edge_open_nothing() {
        let mut h = boxed();
        h.app
            .run(
                "select.set",
                json!({"items": [{"type": "face", "body": "Body1", "point": [10, 10, 10]}, {"type": "edge", "body": "Body1", "point": [10, 0, 0]}]}),
            )
            .unwrap();
        after_pick(&mut h.app);
        assert!(h.app.dialog.is_none());
    }

    #[test]
    fn faces_of_two_bodies_offer_align_and_replace_face_first_each_with_both_picks() {
        let mut h = boxed();
        h.app.run("solid.box", json!({"length": 20, "width": 20, "height": 25, "corner": [40, 0, 0], "operation": "new_body"})).unwrap();
        h.settle();
        h.app
            .run(
                "select.set",
                json!({"items": [{"type": "face", "body": "Body1", "point": [10, 10, 10]}, {"type": "face", "body": "Body2", "point": [50, 10, 25]}]}),
            )
            .unwrap();
        let items = crate::creative_mode::pill_items(&h.app);
        let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(&ids[..2], ["solid.align", "solid.replace_face"], "{ids:?}");
        crate::context_menu::run_item(&mut h.app, &items[1], egui::Pos2::ZERO);
        let d = h.app.dialog.as_ref().expect("Replace Face opened");
        assert!(matches!(d.inputs[0].items.as_slice(), [Sel::Face { body, .. }] if body == "Body1"), "{:?}", d.inputs);
        assert!(matches!(d.inputs[1].items.as_slice(), [Sel::Face { body, .. }] if body == "Body2"), "{:?}", d.inputs);
        crate::dialogs::confirm(&mut h.app);
        h.frames(6);
        h.settle();
        assert!((bounds(&h, "Body1").1.z - 25.0).abs() < 1e-6, "the first face goes to the second");
    }
}
