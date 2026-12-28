//! Smart Extrude in the real window (#1257): the direction follows the side a profile is picked
//! from, a drag into a body cuts and stays a Cut past the far side, and explicit choices win.
use crate::dialogs::{Dialog, Kind};
use crate::scenario::Harness;
use cad_values::Vec3;
use serde_json::json;
use solidcraft_engine::geom::prelude::*;

const JOIN: usize = 1;
const CUT: usize = 2;

/// The extrude window's direction, operation and whether the operation is still automatic.
fn state(h: &Harness) -> (usize, usize, bool) {
    let Some(Dialog { kind: Kind::Extrude { direction, operation, auto_op, .. }, .. }) = &h.app.dialog else {
        panic!("extrude dialog: {:?}", h.app.dialog)
    };
    (*direction, *operation, *auto_op)
}

fn bounds_z(h: &Harness) -> (f64, f64) {
    let st = h.app.session.world_state().unwrap();
    let b = st.bodies.last().expect("a body").mesh().bounds();
    (b.min.z, b.max.z)
}

fn volume(h: &Harness) -> f64 {
    let st = h.app.session.world_state().unwrap();
    st.bodies.iter().map(|b| solidcraft_engine::doc::kernel::measure(&b.body).unwrap().volume).sum()
}

/// A sketch on XY extruded from the top view goes up, and from the bottom view goes down.
#[test]
fn a_profile_picked_from_below_extrudes_down() {
    for (view, dir, z) in [("top", 0, (0.0, 10.0)), ("bottom", 1, (-10.0, 0.0))] {
        let mut h = Harness::new();
        h.app.run("sketch.create", json!({"plane":"XY"})).unwrap();
        h.app.run("sketch.rectangle.two_point", json!({"p0":[0,0],"p1":[20,20]})).unwrap();
        h.app.run("sketch.finish", json!({})).unwrap();
        h.app.run("select.clear", json!({})).unwrap();
        h.step(&json!({"call":"ui.view","params":{"view":view}})).unwrap();
        h.settle();
        h.step(&json!({"start":"solid.extrude"})).unwrap();
        // Pick the profile in the viewport, as a hand does.
        h.step(&json!({"click":{"world":[10,10,0]}})).unwrap();
        h.frames(2);
        assert_eq!(h.app.dialog.as_ref().unwrap().inputs[0].items.len(), 1, "{view}: the profile is picked");
        assert_eq!(state(&h).0, dir, "{view}: direction");
        h.step(&json!({"key":"Enter"})).unwrap();
        assert!(h.app.dialog.is_none(), "{view}: OK");
        let (lo, hi) = bounds_z(&h);
        assert!((lo - z.0).abs() < 1e-6 && (hi - z.1).abs() < 1e-6, "{view}: the body spans z {lo}..{hi}");
    }
}

/// A 20 x 20 x 10 box and an extrude from its top: the top face itself (Press Pull), or a
/// 10 x 10 square sketched on it.
fn box_with_top_extrude(face: bool) -> Harness {
    let mut h = Harness::new();
    h.app.run("solid.box", json!({"length":20,"width":20,"height":10,"corner":[0,0,0]})).unwrap();
    if !face {
        h.app.run("sketch.create", json!({"plane":{"origin":[0,0,10],"x_dir":[1,0,0],"y_dir":[0,1,0]}})).unwrap();
        h.app.run("sketch.rectangle.two_point", json!({"p0":[5,5],"p1":[15,15]})).unwrap();
        h.app.run("sketch.finish", json!({})).unwrap();
        h.app.run("select.clear", json!({})).unwrap();
    }
    h.step(&json!({"call":"ui.view","params":{"view":"home"}})).unwrap();
    h.step(&json!({"call":"ui.view","params":{"view":"fit"}})).unwrap();
    h.settle();
    if face {
        h.step(&json!({"start":"solid.press_pull"})).unwrap();
        h.step(&json!({"click":{"world":[10,10,10]}})).unwrap();
    } else {
        // The new sketch's profile is taken at once.
        h.step(&json!({"start":"solid.extrude"})).unwrap();
    }
    h.frames(2);
    assert_eq!(h.app.dialog.as_ref().unwrap().inputs[0].items.len(), 1, "the top is picked");
    h
}

fn drag_to(h: &mut Harness, z: f64) {
    h.step(&json!({"drag":[{"handle":"arrow"},{"world":[10,10,z]}]})).unwrap();
    h.frames(2);
}

/// Pushed into the box the top cuts; dragged on far past the bottom it stays a Cut (a cut
/// through), for a face (Press Pull) and a profile on it alike.
#[test]
fn a_drag_past_the_far_side_stays_a_cut() {
    for face in [true, false] {
        let mut h = box_with_top_extrude(face);
        assert_eq!(state(&h), (0, JOIN, true), "face {face}: outward from the top: Join");
        drag_to(&mut h, 5.0);
        assert_eq!(state(&h), (0, CUT, true), "face {face}: into the box: Cut");
        drag_to(&mut h, -40.0);
        assert_eq!(state(&h), (0, CUT, true), "face {face}: far past the bottom: still Cut");
        if face {
            continue;
        }
        h.step(&json!({"key":"Enter"})).unwrap();
        assert!(h.app.dialog.is_none());
        assert!((volume(&h) - (4000.0 - 1000.0)).abs() < 1e-6, "a square hole right through: {}", volume(&h));
    }
}

/// The reverse of a drag: out the other side of zero the choice is made afresh.
#[test]
fn reversing_past_the_start_joins_again() {
    let mut h = box_with_top_extrude(true);
    drag_to(&mut h, 4.0);
    assert_eq!(state(&h).1, CUT);
    drag_to(&mut h, 16.0);
    assert_eq!(state(&h), (0, JOIN, true), "pulled out: Join");
    h.step(&json!({"key":"Enter"})).unwrap();
    assert!((volume(&h) - 20.0 * 20.0 * 16.0).abs() < 1e-6, "{}", volume(&h));
}

/// Reverse is an explicit choice: the operation stops following the geometry.
#[test]
fn an_explicit_reverse_keeps_the_operation() {
    let mut h = box_with_top_extrude(true);
    h.step(&json!({"widget":"Reverse Direction"})).unwrap();
    h.frames(2);
    assert_eq!(state(&h), (1, JOIN, false), "reversed into the box, the operation stays as it was");
    drag_to(&mut h, 2.0);
    assert_eq!(state(&h), (1, JOIN, false));
}

/// Choose Operation › Cut in the open window, as a person does.
fn choose_cut(h: &mut Harness) {
    h.step(&json!({"click": {"handle": "dialog:Operation"}})).unwrap();
    h.frames(2);
    h.step(&json!({"click": {"handle": "dialog:Operation:Cut"}})).unwrap();
    h.frames(3);
}

/// #18243: choosing Cut by hand on a profile that sits on a body points the extrude into the body;
/// a direction set by hand stays, and Extrude opens with its usual operation (no remembered one).
#[test]
fn choosing_cut_points_the_extrude_into_the_body() {
    let mut h = box_with_top_extrude(false);
    assert_eq!(state(&h), (0, JOIN, true), "it opens pointing away, with its usual operation");
    choose_cut(&mut h);
    assert_eq!(state(&h), (1, CUT, false), "Cut turns the direction into the box");
    h.step(&json!({"key":"Enter"})).unwrap();
    let (lo, hi) = bounds_z(&h);
    assert!((lo - 0.0).abs() < 1e-6 && (hi - 10.0).abs() < 1e-6, "the cut stays inside the box: z {lo}..{hi}");

    // A direction chosen first is kept.
    let mut h = box_with_top_extrude(false);
    h.step(&json!({"widget":"Reverse Direction"})).unwrap();
    h.step(&json!({"widget":"Reverse Direction"})).unwrap();
    h.frames(2);
    assert_eq!(state(&h).0, 0);
    choose_cut(&mut h);
    assert_eq!(state(&h), (0, CUT, false), "a direction set by hand stays");

    // The next Extrude does not remember Cut.
    let mut h = box_with_top_extrude(false);
    choose_cut(&mut h);
    h.step(&json!({"key":"Escape"})).unwrap();
    h.step(&json!({"start":"solid.extrude"})).unwrap();
    h.frames(2);
    assert_ne!(state(&h).1, CUT, "Extrude keeps its normal default operation");
}

/// A Cut latched for a drag into the box gives way once the extrude starts from the bottom
/// face: from there the same distance goes out of the box, so it joins (#467).
#[test]
fn a_new_start_object_decides_the_operation_again() {
    let mut h = box_with_top_extrude(false);
    drag_to(&mut h, 5.0);
    assert_eq!(state(&h), (0, CUT, true), "into the box: Cut");
    // Start: From Object, the box's bottom face (as the Start choice and a pick there make it).
    let st = crate::open_meshing::session_world(&h.app.session);
    let b = st.bodies.first().expect("the box");
    let bottom =
        (0..64).find(|i| b.body.planar_face(*i).is_some_and(|p| p.normal().z < -0.99 && p.origin.z.abs() < 1e-9)).expect("the box's bottom face");
    let face = solidcraft_engine::Sel::Face { body: b.name.clone(), index: bottom, point: cad_values::Vec3::new(10.0, 10.0, 0.0) };
    if let Some(d) = &mut h.app.dialog {
        let mut from = crate::selection::SelInput::new("From Object", crate::selection::FACES | crate::selection::VERTICES, false);
        from.items.push(face);
        d.inputs.push(from);
    }
    h.frames(2);
    let from = h.app.dialog.as_ref().unwrap().inputs.iter().find(|i| i.label == "From Object").unwrap();
    assert_eq!(from.items.len(), 1, "the bottom face is the start");
    assert_eq!(state(&h), (0, JOIN, true), "from the bottom face, 5 mm down: Join");
    h.step(&json!({"key":"Enter"})).unwrap();
    assert!(h.app.dialog.is_none());
    assert!((volume(&h) - (4000.0 + 500.0)).abs() < 1e-6, "a 10 x 10 x 5 block under the box: {}", volume(&h));
}

/// Press Pull on a hole's wall shows an arrow along the wall's normal: dragged 2 mm towards the
/// axis, the 5 mm hole closes to 3 mm (#2873).
#[test]
fn press_pull_drags_a_hole_wall() {
    let mut h = Harness::new();
    h.app.run("solid.box", json!({"length":40,"width":30,"height":20})).unwrap();
    h.app.run("solid.cylinder", json!({"radius":5,"height":20,"base":[20,15,0],"operation":"cut"})).unwrap();
    let st = h.app.session.model.state();
    let wall = st.body("Body1").unwrap().body.faces(0.01).unwrap().into_iter().find(|f| f.plane_normal.is_none()).unwrap().index;
    drop(st);
    h.step(&json!({"call":"ui.view","params":{"view":"home"}})).unwrap();
    h.step(&json!({"call":"ui.view","params":{"view":"fit"}})).unwrap();
    h.settle();
    let p = cad_values::Vec3::new(25.0, 15.0, 10.0);
    h.app.session.selection = vec![solidcraft_engine::Sel::Face { body: "Body1".into(), index: wall, point: p }];
    h.step(&json!({"start":"solid.press_pull"})).unwrap();
    h.frames(2);
    h.step(&json!({"drag":[{"handle":"arrow"},{"world":[23,15,10]}]})).unwrap();
    h.frames(2);
    let Some(Dialog { kind: Kind::OffsetFaces { distance }, .. }) = &h.app.dialog else { panic!("offset dialog: {:?}", h.app.dialog) };
    let d = h.app.session.doc.eval(distance, solidcraft_engine::doc::expr::Kind::Length).unwrap();
    assert!((d - 2.0).abs() < 0.05, "{distance}");
    h.step(&json!({"key":"Enter"})).unwrap();
    assert!(h.app.dialog.is_none());
    let v = volume(&h);
    assert!((v - (24000.0 - std::f64::consts::PI * 9.0 * 20.0)).abs() / v < 5e-4, "{v}");
}

/// Pressing on a top face and pulling it up extrudes it by the distance dragged, without any
/// tool being started; letting go leaves the window open until OK.
#[test]
fn pulling_a_face_up_extrudes_it() {
    let mut h = Harness::new();
    h.app.preferences.direct_interaction = true;
    h.app.run("solid.box", json!({"length":20,"width":20,"height":10,"corner":[0,0,0]})).unwrap();
    h.step(&json!({"call":"ui.view","params":{"view":"home"}})).unwrap();
    h.step(&json!({"call":"ui.view","params":{"view":"fit"}})).unwrap();
    h.settle();
    h.step(&json!({"drag":[{"world":[10,10,10]},{"world":[10,10,20]}]})).unwrap();
    h.frames(4);
    assert!(h.app.dialog.is_some(), "the window stays open after the release");
    assert_eq!(state(&h), (0, JOIN, true), "pulled out: Join");
    h.step(&json!({"key":"Enter"})).unwrap();
    assert!(h.app.dialog.is_none(), "OK applied the extrude");
    let (lo, hi) = bounds_z(&h);
    assert!(lo.abs() < 1e-6 && hi > 10.5, "the box grew upward: z {lo}..{hi}");
}

/// In Creative Mode the release applies the pull: no window is left waiting for OK.
#[test]
fn in_creative_mode_the_release_applies_the_pull() {
    let mut h = Harness::new();
    h.app.preferences.creative_mode = true;
    h.app.run("solid.box", json!({"length":20,"width":20,"height":10,"corner":[0,0,0]})).unwrap();
    h.step(&json!({"call":"ui.view","params":{"view":"home"}})).unwrap();
    h.step(&json!({"call":"ui.view","params":{"view":"fit"}})).unwrap();
    h.settle();
    h.step(&json!({"drag":[{"world":[10,10,10]},{"world":[10,10,20]}]})).unwrap();
    h.frames(6);
    h.settle();
    assert!(h.app.dialog.is_none(), "the release applied the extrude");
    let (lo, hi) = bounds_z(&h);
    assert!(lo.abs() < 1e-6 && hi > 10.5, "the box grew upward: z {lo}..{hi}");
}

/// In Creative Mode the pull applies where the pointer was let go: pulled from the top face at
/// z = 10 to z = 20, the box ends at 20, the release frame's movement included.
#[test]
fn in_creative_mode_the_pull_applies_where_it_was_let_go() {
    let mut h = Harness::new();
    h.app.preferences.creative_mode = true;
    h.app.run("solid.box", json!({"length":20,"width":20,"height":10,"corner":[0,0,0]})).unwrap();
    h.step(&json!({"call":"ui.view","params":{"view":"home"}})).unwrap();
    h.step(&json!({"call":"ui.view","params":{"view":"fit"}})).unwrap();
    h.settle();
    h.step(&json!({"drag":[{"world":[10,10,10]},{"world":[10,10,20]}]})).unwrap();
    h.frames(6);
    h.settle();
    assert!(h.app.dialog.is_none(), "the release applied the extrude");
    let (_, hi) = bounds_z(&h);
    assert!((hi - 20.0).abs() < 0.5, "the top is where the pointer was let go: z {hi}");
}

/// A 20 x 20 x 10 box in Creative Mode, its top pulled from z 10 to z 20.
fn pulled_box() -> Harness {
    let mut h = Harness::new();
    h.app.preferences.creative_mode = true;
    h.app.run("solid.box", json!({"length":20,"width":20,"height":10,"corner":[0,0,0]})).unwrap();
    pull_top(&mut h, 10.0, 20.0);
    assert!((bounds_z(&h).1 - 20.0).abs() < 1e-6, "{:?}", bounds_z(&h));
    h
}

/// Drag the top face from height `from` to height `to` and let go.
fn pull_top(h: &mut Harness, from: f64, to: f64) {
    h.step(&json!({"call":"ui.view","params":{"view":"home"}})).unwrap();
    h.step(&json!({"call":"ui.view","params":{"view":"fit"}})).unwrap();
    h.settle();
    h.step(&json!({"drag":[{"world":[10,10,from]},{"world":[10,10,to]}]})).unwrap();
    h.frames(6);
    h.settle();
    assert!(h.app.dialog.is_none(), "the release applied the pull");
}

/// A box in Creative Mode on a touchscreen, and where its top's middle and 10 mm above it show.
fn touch_box() -> (Harness, egui::Pos2, egui::Pos2) {
    let mut h = Harness::new();
    h.app.preferences.creative_mode = true;
    h.app.preferences.touchscreen_navigation = true;
    h.app.run("solid.box", json!({"length":20,"width":20,"height":10,"corner":[0,0,0]})).unwrap();
    h.step(&json!({"call":"ui.view","params":{"view":"home"}})).unwrap();
    h.step(&json!({"call":"ui.view","params":{"view":"fit"}})).unwrap();
    h.settle();
    let proj = crate::viewport::projection(&h.app, h.app.viewport.rect.unwrap());
    let at = |z| proj.to_screen(Vec3::new(10.0, 10.0, z)).unwrap();
    let (from, to) = (at(10.0), at(20.0));
    (h, from, to)
}

fn finger(id: u64, phase: egui::TouchPhase, pos: egui::Pos2) -> egui::Event {
    egui::Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(id), phase, pos, force: None }
}

fn press(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE }
}

/// A finger goes down at `from` and moves to `to`, as the web app reports it: `pointerdown` makes
/// a press of its own before the touch does.
fn finger_to(h: &mut Harness, from: egui::Pos2, to: egui::Pos2) {
    h.frame_with(vec![press(from, true)]);
    h.frame_with(vec![press(from, true), finger(1, egui::TouchPhase::Start, from)]);
    for k in 1..=10 {
        let at = from + (to - from) * (k as f32 / 10.0);
        h.frame_with(vec![egui::Event::PointerMoved(at), finger(1, egui::TouchPhase::Move, at)]);
    }
}

fn lift(h: &mut Harness, at: egui::Pos2) {
    h.frame_with(vec![press(at, false), egui::Event::PointerGone, finger(1, egui::TouchPhase::End, at)]);
    h.frames(6);
    h.settle();
}

/// Without a pen a finger pulls the face it lands on as the mouse does, and the view stays put.
#[test]
fn in_creative_mode_a_finger_pulls_a_face() {
    let (mut h, from, to) = touch_box();
    let view = h.app.cam;
    finger_to(&mut h, from, to);
    lift(&mut h, to);
    assert_eq!(h.app.cam, view, "the view did not turn");
    assert!(h.app.dialog.is_none(), "the release applied the pull");
    assert!((bounds_z(&h).1 - 20.0).abs() < 0.5, "{:?}", bounds_z(&h));
    // And once more, on the face where it is now.
    let proj = crate::viewport::projection(&h.app, h.app.viewport.rect.unwrap());
    let at = |z| proj.to_screen(Vec3::new(10.0, 10.0, z)).unwrap();
    let (from, to) = (at(20.0), at(15.0));
    finger_to(&mut h, from, to);
    lift(&mut h, to);
    assert!((bounds_z(&h).1 - 15.0).abs() < 0.5, "{:?}", bounds_z(&h));
}

/// Along a face, or from empty space, the finger turns the view and the model stays as it is.
#[test]
fn in_creative_mode_a_finger_that_pulls_nothing_turns_the_view() {
    let (mut h, face, _) = touch_box();
    // The nearest place below or beside the box with nothing under it.
    let proj = crate::viewport::projection(&h.app, h.app.viewport.rect.unwrap());
    let empty = (4..40)
        .flat_map(|k| [egui::vec2(0.0, 1.0), egui::vec2(1.0, 0.3), egui::vec2(-1.0, 0.3)].map(|way| face + way * (k as f32 * 15.0)))
        .find(|p| crate::viewport::pick(&h.app, &proj, *p).is_empty())
        .expect("an empty place");
    for (from, by) in [(face, egui::vec2(90.0, 0.0)), (empty, egui::vec2(0.0, -60.0))] {
        let view = h.app.cam;
        finger_to(&mut h, from, from + by);
        lift(&mut h, from + by);
        assert_ne!(h.app.cam, view, "{by:?}");
        assert!(h.app.dialog.is_none());
        assert!((bounds_z(&h).1 - 10.0).abs() < 1e-6, "{:?}", bounds_z(&h));
        h.step(&json!({"call":"ui.view","params":{"view":"home"}})).unwrap();
        h.step(&json!({"call":"ui.view","params":{"view":"fit"}})).unwrap();
        h.settle();
    }
}

/// A second finger takes a pull back and moves the view.
#[test]
fn in_creative_mode_a_second_finger_leaves_the_pull() {
    use egui::TouchPhase::{End, Move, Start};
    let (mut h, from, to) = touch_box();
    finger_to(&mut h, from, to);
    assert!(h.app.dialog.is_some(), "pulling");
    let view = h.app.cam;
    let other = to + egui::vec2(120.0, 0.0);
    h.frame_with(vec![finger(2, Start, other)]);
    assert!(h.app.dialog.is_none(), "the pull is left");
    h.frames(2);
    let by = egui::vec2(40.0, 30.0);
    h.frame_with(vec![egui::Event::PointerMoved(to + by), finger(1, Move, to + by), finger(2, Move, other + by)]);
    assert_ne!(
        h.app.cam.target,
        view.target,
        "two fingers move the view; over the first: {:?}, over the second: {:?}",
        h.ctx.layer_id_at(to + by),
        h.ctx.layer_id_at(other + by)
    );
    h.frame_with(vec![finger(2, End, other + by)]);
    lift(&mut h, to + by);
    assert!(h.app.dialog.is_none());
    assert!((bounds_z(&h).1 - 10.0).abs() < 1e-6, "{:?}", bounds_z(&h));
}

/// With a tool's window open a finger turns the view from the model and from empty space, and
/// drags the window's own arrow; the window stays open.
#[test]
fn in_creative_mode_a_finger_turns_the_view_with_a_tool_window_open_and_drags_its_arrow() {
    use egui::TouchPhase::{End, Move, Start};
    let distance = |h: &Harness| match h.app.dialog.as_ref().map(|d| &d.kind) {
        Some(crate::dialogs::Kind::Extrude { distance, .. }) => distance.clone(),
        _ => panic!("the Extrude window is open"),
    };
    let (mut h, face, _) = touch_box();
    h.step(&json!({"click":{"world":[10,10,10]}})).unwrap();
    h.app.start("solid.press_pull");
    h.settle();
    h.frames(3);
    let before = distance(&h);
    // Along the face, which the arrow stands on: from beside the arrow.
    let from = face + egui::vec2(-40.0, 10.0);
    let view = h.app.cam;
    finger_to(&mut h, from, from + egui::vec2(-60.0, 30.0));
    lift(&mut h, from + egui::vec2(-60.0, 30.0));
    assert_ne!(h.app.cam, view, "the view turned");
    assert_eq!(distance(&h), before, "and the window kept its distance");
    assert!((bounds_z(&h).1 - 10.0).abs() < 1e-6, "nothing was applied: {:?}", bounds_z(&h));

    let view = h.app.cam;
    let arrow = crate::scenario::handle_at("arrow").expect("the Extrude arrow");
    let proj = crate::viewport::projection(&h.app, h.app.viewport.rect.unwrap());
    let along = proj.to_screen(Vec3::new(10.0, 10.0, 20.0)).unwrap() - proj.to_screen(Vec3::new(10.0, 10.0, 10.0)).unwrap();
    let to = arrow + along * 0.8;
    finger_to(&mut h, arrow, to);
    assert_eq!(h.app.cam, view, "the arrow has the finger");
    let dragged = distance(&h);
    assert_ne!(dragged, before, "the arrow follows the finger");
    // A second finger moves the view and leaves the arrow where it is.
    let other = to + egui::vec2(150.0, 40.0);
    h.frame_with(vec![finger(2, Start, other)]);
    h.frames(2);
    let by = egui::vec2(30.0, 25.0);
    h.frame_with(vec![egui::Event::PointerMoved(to + by), finger(1, Move, to + by), finger(2, Move, other + by)]);
    assert_eq!(distance(&h), dragged, "the arrow was let go");
    assert_ne!(h.app.cam.target, view.target, "two fingers move the view");
    h.frame_with(vec![finger(2, End, other + by)]);
    lift(&mut h, to + by);
    assert_eq!(distance(&h), dragged);
}

/// With a pen in use the pen pulls, and a finger on a face turns the view.
#[test]
fn with_a_pen_a_finger_on_a_face_turns_the_view() {
    let (mut h, from, to) = touch_box();
    h.app.pen_seen = true;
    let view = h.app.cam;
    finger_to(&mut h, from, to);
    lift(&mut h, to);
    assert_ne!(h.app.cam, view);
    assert!((bounds_z(&h).1 - 10.0).abs() < 1e-6, "{:?}", bounds_z(&h));
}

fn feature_names(h: &Harness) -> Vec<String> {
    h.app.session.doc.features.iter().map(|f| f.name.clone()).collect()
}

/// The operation of the last extrude.
fn last_operation(h: &Harness) -> usize {
    let kind = h.app.session.doc.features.iter().rev().find_map(|f| match &f.kind {
        solidcraft_engine::doc::FeatureKind::Extrude { operation, .. } => Some(crate::dialogs::op_index(operation)),
        _ => None,
    });
    kind.expect("an extrude")
}

/// In Creative Mode pulling the same face again changes the extrude it made, further out and back
/// in, and one Undo takes back one pull.
#[test]
fn in_creative_mode_pulling_the_same_face_again_changes_its_extrude() {
    let mut h = pulled_box();
    let steps = feature_names(&h);
    pull_top(&mut h, 20.0, 30.0);
    assert_eq!(feature_names(&h), steps, "no step was added");
    assert!((bounds_z(&h).1 - 30.0).abs() < 0.5, "{:?}", bounds_z(&h));
    let top = bounds_z(&h).1;
    pull_top(&mut h, top, 15.0);
    assert_eq!(feature_names(&h), steps);
    assert!((bounds_z(&h).1 - 15.0).abs() < 0.5, "{:?}", bounds_z(&h));
    h.app.run("edit.undo", json!({})).unwrap();
    assert!((bounds_z(&h).1 - top).abs() < 1e-6, "{:?}", bounds_z(&h));
}

/// Pushed past where it started the join becomes a cut, and pulled out again a join.
#[test]
fn in_creative_mode_a_pull_past_its_start_turns_from_join_to_cut_and_back() {
    let mut h = pulled_box();
    let steps = feature_names(&h);
    assert_eq!(last_operation(&h), JOIN);
    pull_top(&mut h, 20.0, 5.0);
    let top = bounds_z(&h).1;
    assert!((top - 5.0).abs() < 0.5, "cut into the box: {top}");
    assert_eq!((last_operation(&h), feature_names(&h)), (CUT, steps.clone()));
    pull_top(&mut h, top, 15.0);
    assert!((bounds_z(&h).1 - 15.0).abs() < 0.5, "{:?}", bounds_z(&h));
    assert_eq!((last_operation(&h), feature_names(&h)), (JOIN, steps));
}

/// Pushed back to exactly where it started, the extrude is gone from the history.
#[test]
fn in_creative_mode_a_pull_back_to_its_start_deletes_the_extrude() {
    let mut h = pulled_box();
    pull_top(&mut h, 20.0, 10.0);
    assert!((bounds_z(&h).1 - 10.0).abs() < 1e-6, "{:?}", bounds_z(&h));
    assert_eq!(feature_names(&h).len(), 1, "only the box is left: {:?}", feature_names(&h));
}

/// Steps made after the extrude stay, and follow its new distance.
#[test]
fn in_creative_mode_pulling_a_face_again_keeps_the_later_steps() {
    let mut h = pulled_box();
    h.app.run("solid.fillet", json!({"edges":[[0,0,15]],"radius":3})).unwrap();
    h.frames(2);
    let steps = feature_names(&h);
    pull_top(&mut h, 20.0, 30.0);
    assert_eq!(feature_names(&h), steps);
    let top = bounds_z(&h).1;
    assert!((top - 30.0).abs() < 0.5, "{top}");
    let rounded = (400.0 - 9.0 * (1.0 - std::f64::consts::FRAC_PI_4)) * top;
    assert!((volume(&h) - rounded).abs() < 1.0, "the round runs the whole height: {} vs {rounded}", volume(&h));
}

/// A distance written as a formula is kept: the pull adds a step of its own.
#[test]
fn in_creative_mode_a_pull_does_not_overwrite_a_formula() {
    let mut h = Harness::new();
    h.app.preferences.creative_mode = true;
    h.app.run("solid.box", json!({"length":20,"width":20,"height":10,"corner":[0,0,0]})).unwrap();
    h.app.run("solid.press_pull", json!({"face":[10,10,10],"distance":"5 mm + 5 mm"})).unwrap();
    let steps = h.app.session.doc.features.len();
    pull_top(&mut h, 20.0, 30.0);
    assert!(h.app.session.doc.features.len() > steps, "{:?}", feature_names(&h));
    assert!((bounds_z(&h).1 - 30.0).abs() < 0.5, "{:?}", bounds_z(&h));
    let kept = h
        .app
        .session
        .doc
        .features
        .iter()
        .any(|f| matches!(&f.kind, solidcraft_engine::doc::FeatureKind::Extrude { extent, .. } if extent.distance.contains('+')));
    assert!(kept, "the formula is still there");
}

/// A pull that goes on over a floating panel (the Bill of Materials) keeps following the pointer
/// and ends where the same pull ends with no panel (#25872).
#[test]
fn a_pull_keeps_following_the_pointer_over_a_floating_panel() {
    let setup = |panel: bool| {
        let mut h = Harness::new();
        h.app.preferences.direct_interaction = true;
        h.app.run("solid.box", json!({"length":20,"width":20,"height":10,"corner":[0,0,0]})).unwrap();
        h.step(&json!({"call":"ui.view","params":{"view":"home"}})).unwrap();
        h.step(&json!({"call":"ui.view","params":{"view":"fit"}})).unwrap();
        h.settle();
        if panel {
            h.call("ui.start", json!({"command":"assembly.bom"}));
            h.frames(3);
        }
        let [x, y] = h.at(&json!({"world":[10,10,10]})).expect("on screen");
        (h, egui::pos2(x as f32, y as f32))
    };
    let (h, a) = setup(true);
    let panel = crate::shell::covered_rects(&h.app)
        .into_iter()
        .filter(|r| r.min.x > a.x && r.min.y < a.y - 120.0)
        .min_by(|p, q| p.min.x.total_cmp(&q.min.x))
        .expect("the Bill of Materials floats up and right of the face");
    // Test change: aimed 200 px above the face, kept 20 to 60 px into the panel, not always 60 px
    // into it. The panels below the view navigator put the panel's top at y 289 instead of 165, so
    // the old aim gave only a 90 px pull that ended at 12 mm with and without the panel. A panel
    // as high as before keeps the old aim.
    let b = egui::pos2(panel.center().x, (a.y - 200.0).clamp(panel.min.y + 20.0, panel.min.y + 60.0));
    let mut tops = Vec::new();
    for open in [true, false] {
        let (mut h, a) = setup(open);
        assert_eq!(crate::shell::covered(&h.app, b), open, "panel open {open}");
        h.step(&json!({"drag":[[a.x,a.y],[a.x,a.y-20.0],[b.x,b.y]],"steps":12})).unwrap();
        h.frames(4);
        assert!(h.app.dialog.is_some(), "panel open {open}: the pull opened the window");
        h.step(&json!({"key":"Enter"})).unwrap();
        tops.push(bounds_z(&h).1);
    }
    assert!(tops[1] > 12.0, "the pull went up: {tops:?}");
    assert!((tops[0] - tops[1]).abs() < 0.05, "over the panel and without it: {tops:?}");
}

/// The last move and the release in one frame (a quick flick, or input queued while the app is
/// busy) end the pull where the button went up, as when the release comes alone (#26394).
#[test]
fn a_move_that_arrives_with_the_release_still_moves_the_pull() {
    let pull = |one_frame: bool| {
        let mut h = Harness::new();
        h.app.preferences.direct_interaction = true;
        h.app.run("solid.box", json!({"length":20,"width":20,"height":10,"corner":[0,0,0]})).unwrap();
        h.step(&json!({"call":"ui.view","params":{"view":"home"}})).unwrap();
        h.step(&json!({"call":"ui.view","params":{"view":"fit"}})).unwrap();
        h.settle();
        let [a, b, c] = [10, 12, 17].map(|z| h.at(&json!({"world":[10,10,z]})).expect("on screen")).map(|[x, y]| egui::pos2(x as f32, y as f32));
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        h.frame_with(vec![egui::Event::PointerMoved(a)]);
        h.frame_with(vec![button(a, true)]);
        h.frame_with(vec![egui::Event::PointerMoved(b)]);
        h.frame_with(vec![egui::Event::PointerMoved(b)]);
        if one_frame {
            h.frame_with(vec![egui::Event::PointerMoved(c), button(c, false)]);
        } else {
            h.frame_with(vec![egui::Event::PointerMoved(c)]);
            h.frame_with(vec![button(c, false)]);
        }
        h.frames(3);
        match h.app.dialog.as_ref().map(|d| &d.kind) {
            Some(Kind::Extrude { distance, .. }) => distance.clone(),
            other => panic!("one frame {one_frame}: no extrude window ({})", other.is_some()),
        }
    };
    assert_eq!(pull(false), "7.00 mm", "the release alone");
    assert_eq!(pull(true), "7.00 mm", "the move with the release");
}

/// Direct interaction is a setting, off until someone turns it on: a pull then does nothing.
#[test]
fn direct_interaction_is_off_until_the_setting_is_on() {
    let mut h = Harness::new();
    assert!(!h.app.preferences.direct_interaction);
    h.app.run("solid.box", json!({"length":20,"width":20,"height":10,"corner":[0,0,0]})).unwrap();
    h.step(&json!({"call":"ui.view","params":{"view":"home"}})).unwrap();
    h.step(&json!({"call":"ui.view","params":{"view":"fit"}})).unwrap();
    h.settle();
    let before = volume(&h);
    h.step(&json!({"drag":[{"world":[10,10,10]},{"world":[10,10,20]}]})).unwrap();
    h.frames(4);
    assert!(h.app.dialog.is_none(), "no extrude window");
    assert!((volume(&h) - before).abs() < 1e-6);
}

/// A press on a face that moves sideways is still a box selection: nothing is extruded.
#[test]
fn dragging_sideways_over_a_face_does_not_extrude() {
    let mut h = Harness::new();
    h.app.preferences.direct_interaction = true;
    h.app.run("solid.box", json!({"length":20,"width":20,"height":10,"corner":[0,0,0]})).unwrap();
    h.step(&json!({"call":"ui.view","params":{"view":"home"}})).unwrap();
    h.step(&json!({"call":"ui.view","params":{"view":"fit"}})).unwrap();
    h.settle();
    let before = volume(&h);
    h.step(&json!({"drag":[{"world":[10,10,10]},{"world":[18,10,10]}]})).unwrap();
    h.frames(4);
    assert!(h.app.dialog.is_none());
    assert!((volume(&h) - before).abs() < 1e-6);
}

/// A sideways drag from a face draws a box; a release frame that brings an upward move with it
/// ends that box and does not start a pull (#26394).
#[test]
fn a_sideways_box_drag_released_with_an_upward_move_does_not_extrude() {
    let mut h = Harness::new();
    h.app.preferences.direct_interaction = true;
    h.app.run("solid.box", json!({"length":20,"width":20,"height":10,"corner":[0,0,0]})).unwrap();
    h.step(&json!({"call":"ui.view","params":{"view":"home"}})).unwrap();
    h.step(&json!({"call":"ui.view","params":{"view":"fit"}})).unwrap();
    h.settle();
    let [x, y] = h.at(&json!({"world":[10,10,10]})).expect("on screen");
    let a = egui::pos2(x as f32, y as f32);
    let (b, c) = (a + egui::vec2(30.0, 0.0), a + egui::vec2(30.0, -200.0));
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    h.frame_with(vec![egui::Event::PointerMoved(a)]);
    h.frame_with(vec![button(a, true)]);
    h.frame_with(vec![egui::Event::PointerMoved(b)]);
    h.frame_with(vec![egui::Event::PointerMoved(b)]);
    assert!(h.app.viewport.boxsel.is_some() && h.app.dialog.is_none(), "sideways: a box");
    h.frame_with(vec![egui::Event::PointerMoved(c), button(c, false)]);
    h.frames(3);
    assert!(h.app.dialog.is_none(), "no extrude window");
}

/// Pulling a face down into the body cuts, and the window waits for OK as well.
#[test]
fn pulling_a_face_down_into_the_body_cuts() {
    let mut h = Harness::new();
    h.app.preferences.direct_interaction = true;
    h.app.run("solid.box", json!({"length":20,"width":20,"height":10,"corner":[0,0,0]})).unwrap();
    h.step(&json!({"call":"ui.view","params":{"view":"home"}})).unwrap();
    h.step(&json!({"call":"ui.view","params":{"view":"fit"}})).unwrap();
    h.settle();
    h.step(&json!({"drag":[{"world":[10,10,10]},{"world":[10,10,5]}]})).unwrap();
    h.frames(4);
    assert_eq!(state(&h).1, CUT, "pushed into the box: Cut");
}

/// The automatic operation probes the bodies' triangles: an open window asks for it once per
/// change of its inputs or the design, not every frame.
#[test]
fn an_open_extrude_asks_for_its_operation_only_when_something_changes() {
    let mut h = box_with_top_extrude(false);
    let asked = crate::dialogs::auto_operation_asked();
    h.frames(20);
    assert_eq!(crate::dialogs::auto_operation_asked(), asked, "nothing changed: not asked again");
    drag_to(&mut h, 5.0);
    assert_eq!(state(&h), (0, CUT, true), "into the box: Cut");
    let after_drag = crate::dialogs::auto_operation_asked();
    assert!(after_drag > asked, "a new distance is asked about");
    h.frames(20);
    assert_eq!(crate::dialogs::auto_operation_asked(), after_drag, "held still: not asked again");
    // A change to the design (another body, out of the extrude's way) is asked about again.
    h.app.run("solid.box", json!({"length":5,"width":5,"height":5,"corner":[50,0,0]})).unwrap();
    h.frames(2);
    assert!(crate::dialogs::auto_operation_asked() > after_drag, "a changed design is asked about");
    assert_eq!(state(&h), (0, CUT, true), "still into the box: Cut");
}

/// #9083: the Extrude window's Options show "Reverse Direction" and "Thin Extrude" whole at
/// 1280 x 720: one line each, no ellipsis, inside the window's clip.
#[test]
fn the_extrude_options_show_their_labels_whole() {
    let mut h = box_with_top_extrude(false);
    h.call("ui.resize", json!({"width": 1280, "height": 720}));
    h.frames(3);
    for label in ["Thin Extrude", "Reverse Direction"] {
        let mut painted = Vec::new();
        for shape in &h.shapes {
            let clip = shape.clip_rect;
            crate::test_support::each_shape(&shape.shape, &mut |shape| {
                if let egui::Shape::Text(text) = shape
                    && text.galley.job.text == label
                {
                    painted.push((
                        text.galley.rows.iter().map(|row| row.text()).collect::<Vec<_>>(),
                        egui::Rect::from_min_size(text.pos, text.galley.size()),
                        clip,
                    ));
                }
            });
        }
        assert!(!painted.is_empty(), "{label} is painted");
        for (rows, rect, clip) in painted {
            assert_eq!(rows, [label], "{label}: one line, no ellipsis");
            assert!(rect.right() <= clip.right() + 0.5, "{label}: {rect:?} is not clipped by {clip:?}");
        }
    }
}
