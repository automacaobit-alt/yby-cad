//! Creative Mode: a lighter way to shape a model in the Design workspace. The YBY CAD app always
//! has it on ([`crate::yby::start`]); the setting's own default is off. With it on:
//!
//! - Pulling a flat face or a profile extrudes or cuts it, as direct interaction does, and the
//!   release applies the change: no window waits for OK (`drag_extrude::end`). Pulling the same
//!   face again changes that extrude rather than adding another.
//! - A pill floats above the selection with the commands that fit it, single or several items:
//!   the features whose window takes the selection come first ([`crate::creative_tools`]: Sketch
//!   and Press Pull on a face, Fillet on an edge, Loft on two profiles, Sweep on a profile and a
//!   path, Mirror and patterns on a body, one-click Join, Cut and Intersect on overlapping
//!   bodies), then the context menu's Move, Appearance, Hide and Delete. Its name chip opens the
//!   full context menu. Every action stays an ordinary command on the timeline.
//! - Dragging an edge across itself rounds it when pulled out of the material and cuts it flat
//!   when pushed in (`drag_fillet`).
//! - Clicking the selected face again, or double-clicking a body, picks the body up: Move's triad
//!   shows on it, and releasing a triad drag applies the move ([`crate::auto_tool`], which also
//!   opens the tool two picks together stand for).
//! - On a touchscreen without a pen, a finger works on what it lands on as the mouse does, and
//!   turns the view from anywhere else ([`finger_works`]). A second finger leaves the pull for
//!   moving and zooming the view.
//! - A click on empty space finishes the open window, as OK does
//!   (`dialogs::finish_on_empty_click`).

use crate::SolveApp;
use crate::context_menu::Target;
use crate::ui_kit::{self, Item};
use solidcraft_engine::Sel;

/// The commands the pill may offer, most useful first. What the selection's context menu does
/// not list, or lists disabled, is left out.
const PILL: [&str; 10] = [
    "sketch.create",
    "solid.press_pull",
    "solid.fillet",
    "solid.chamfer",
    "ui.moveBodies",
    "solid.shell",
    "ui.appearance",
    "ui.hide",
    "ui.delete",
    "inspect.measure",
];

/// The most actions the pill shows beside its name chip; the name chip opens the full menu.
const MAX_ACTIONS: usize = 8;

/// Creative Mode is on.
pub fn on(app: &SolveApp) -> bool {
    app.preferences.creative_mode
}

/// Whether a finger dragged from `from` to `to` works on the model instead of turning the view: it
/// landed on a handle, on something of the open sketch, on a part that moves, or on a face, a
/// profile or an edge the drag pulls. A drag along a face is still the view's.
pub(crate) fn finger_works(app: &mut SolveApp, rect: egui::Rect, from: egui::Pos2, to: egui::Pos2) -> bool {
    use crate::viewport::Hit;
    if !on(app) || app.viewport.card || crate::render_workspace::active(app) || !rect.contains(from) {
        return false;
    }
    let proj = crate::viewport::projection(app, rect);
    if crate::canvas::owns_pointer(app, &proj, from) || matches!(crate::feature_dims::under(from), Some((_, true))) {
        return true;
    }
    if app.tool.is_some() || app.dialog.is_some() {
        return false;
    }
    if let Some(active) = crate::sketch_view::active_sketch(app) {
        return crate::dim_view::hit(from).is_some()
            || crate::viewport::pick(app, &proj, from).first().is_some_and(|hit| {
                matches!(hit, Hit::SketchPoint { sketch, .. } | Hit::SketchMidpoint { sketch, .. } | Hit::SketchCurve { sketch, .. } if *sketch == active)
            });
    }
    if app.session.assembling() {
        return crate::drag_scope::moves_parts(app) && crate::occurrence_drag::grabbed(app, &proj, from).is_some();
    }
    if crate::plane_resize::over(app, &proj, from) || crate::joint_drag::over_jointed(app, &proj, from) {
        return true;
    }
    if crate::occurrence_drag::left_to_the_box(app, &proj, from) {
        return false;
    }
    // The edge first, as for the mouse: it wins over the face beside it.
    crate::drag_fillet::takes(app, &proj, from, to) || crate::drag_extrude::takes(app, &proj, from, to)
}

/// A pull of a face or an edge is under way.
pub(crate) fn pulling(app: &SolveApp) -> bool {
    crate::drag_extrude::started(app) || crate::drag_fillet::started(app)
}

/// Leave the pull under way, with the model as it was before it.
pub(crate) fn cancel_pull(app: &mut SolveApp) {
    crate::drag_extrude::cancel(app);
    crate::drag_fillet::cancel(app);
}

/// In Creative Mode, select the whole of `body`, Move's triad ready to drag on it. False (nothing
/// done) when Creative Mode is off.
pub fn move_body(app: &mut SolveApp, body: &str) -> bool {
    if !on(app) || crate::render_workspace::active(app) {
        return false;
    }
    crate::auto_tool::take_body(app, body)
}

/// The pill's actions for the current selection: the features that fit it
/// ([`crate::creative_tools`]: Join, Cut and Intersect for overlapping bodies, Loft for two
/// profiles, Sweep for a profile and a path, and so on), then the context menu's own commands in
/// [`PILL`] order that are not already there.
pub(crate) fn pill_items(app: &SolveApp) -> Vec<Item> {
    let mut v = crate::creative_tools::items(app);
    let all = crate::context_menu::items(app, &Target::Viewport);
    for id in PILL {
        if !v.iter().any(|i| i.id == id)
            && let Some(item) = all.iter().find(|i| i.id == id && i.enabled)
        {
            v.push(item.clone());
        }
    }
    v.truncate(MAX_ACTIONS);
    v
}

/// What the name chip says: the body the selection is on, or how many things are selected.
fn selection_name(app: &SolveApp) -> String {
    match app.session.selection.as_slice() {
        [Sel::Face { body, .. } | Sel::Edge { body, .. } | Sel::Vertex { body, .. }] | [Sel::Body { name: body }] => crate::i18n::tr_name(body),
        many => app.tr("creative_mode.selected_count").replace("{count}", &many.len().to_string()),
    }
}

/// Whether the pill has a place this frame: Creative Mode on, the Design workspace, something
/// selected, and nothing else in progress (a tool, a sketch, a window, a menu or a pull).
fn wanted(app: &SolveApp) -> bool {
    on(app)
        && !crate::render_workspace::active(app)
        && !app.session.selection.is_empty()
        && app.session.active_sketch.is_none()
        && app.tool.is_none()
        && app.dialog.is_none()
        && app.viewport.context_menu.is_none()
        && !crate::drag_extrude::started(app)
        // Fingers moving the view stop over a panel: the pill would come up under them.
        && !app.viewport.touch.moving()
}

/// Draw the selection pill and run what it is clicked for.
pub(crate) fn overlays(app: &mut SolveApp, ui: &mut egui::Ui) {
    // A modal window or the recovery prompt owns the view: the pill must not sit over it.
    let modal = ui.ctx().memory(|m| m.top_modal_layer().is_some()) || (!app.recoverable.is_empty() && !app.home.open);
    if modal || !wanted(app) {
        crate::shell::register_panel(app, "creative:selection", None);
        return;
    }
    let (Some(bounds), Some(viewport)) = (crate::viewport::selection_bounds(app), app.viewport.rect) else {
        crate::shell::register_panel(app, "creative:selection", None);
        return;
    };
    let t = solidcraft_theme::Tokens::get();
    // The view below the ribbon and clear of the panels floating over it, as the Render
    // workspace's cards use: a selection reaching the top of the view keeps the pill off the ribbon.
    let free = crate::shell::workspace_content(app, crate::shell::panel_bounds(app, crate::shell::content_rect(app, viewport))).shrink(t.space_8);
    let proj = crate::viewport::projection(app, viewport);
    let mut screen = egui::Rect::NOTHING;
    for x in [bounds.min.x, bounds.max.x] {
        for y in [bounds.min.y, bounds.max.y] {
            for z in [bounds.min.z, bounds.max.z] {
                if let Some(p) = proj.to_screen(cad_values::Vec3::new(x, y, z)).filter(|p| p.is_finite()) {
                    screen.extend_with(p);
                }
            }
        }
    }
    let items = pill_items(app);
    // Clear of the triad on selected bodies, whose handles a pill over them would take.
    if let Some(handles) = crate::auto_tool::region(app, &proj) {
        screen = screen.union(handles);
    }
    // A vertex, or an edge seen end-on or square to the screen, spans no area: it still has a pill.
    let seen = if screen.is_positive() { screen } else { screen.expand(1.0) };
    if !seen.is_positive() || !seen.intersects(free) || items.is_empty() {
        crate::shell::register_panel(app, "creative:selection", None);
        return;
    }
    let actions: Vec<_> = items
        .iter()
        .map(|i| ui_kit::StageAction { icon: Some(&*i.icon), label: &i.label, enabled: i.enabled, primary: false, reason: i.tip.as_deref() })
        .collect();
    let anchor = egui::pos2(
        ui_kit::within(screen.center().x, free.left(), free.right()),
        ui_kit::within(screen.top() - t.space_12, free.top(), free.bottom()),
    );
    let name = selection_name(app);
    let ctx = ui.ctx().clone();
    let pill = ui_kit::Container::selection_card(&ctx, egui::Id::unique("creative_selection"), anchor, free, |ui| {
        ui_kit::selection_tools(ui, &name, &actions)
    });
    crate::scenario::publish_rect("creative:selection", pill.response.rect);
    crate::shell::register_panel(app, "creative:selection", Some(pill.response.rect));
    let at = pill.response.rect.left_bottom();
    match pill.inner {
        Some(index) if index < items.len() => crate::context_menu::run_item(app, &items[index], at),
        Some(_) => crate::context_menu::open_for(app, at, Target::Viewport),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::Harness;
    use serde_json::json;

    fn boxed() -> Harness {
        let mut h = Harness::new();
        h.app.run("solid.box", json!({"length":20,"width":20,"height":10,"corner":[0,0,0]})).unwrap();
        h.settle();
        h
    }

    fn ids(h: &Harness) -> Vec<String> {
        pill_items(&h.app).into_iter().map(|i| i.id).collect()
    }

    #[test]
    fn creative_mode_is_off_until_the_setting_is_on() {
        let h = Harness::new();
        assert!(!on(&h.app));
    }

    #[test]
    fn a_flat_face_offers_sketch_and_press_pull_first() {
        let mut h = boxed();
        h.app.run("select.set", json!({"items":[{"type":"face","body":"Body1","point":[10,10,10]}]})).unwrap();
        let ids = ids(&h);
        assert_eq!(ids.first().map(String::as_str), Some("sketch.create"), "{ids:?}");
        assert!(ids.iter().any(|i| i == "solid.press_pull"), "{ids:?}");
        assert!(ids.len() <= MAX_ACTIONS);
    }

    #[test]
    fn an_edge_offers_fillet_and_chamfer() {
        let mut h = boxed();
        h.app.run("select.set", json!({"items":[{"type":"edge","body":"Body1","point":[10,0,10]}]})).unwrap();
        let ids = ids(&h);
        // Fillet then Chamfer, side by side. Pipe can come before them: an edge is a path it
        // takes.
        let at = ids.iter().position(|i| i == "solid.fillet").unwrap_or_else(|| panic!("{ids:?}"));
        assert_eq!(ids.get(at + 1).map(String::as_str), Some("solid.chamfer"), "{ids:?}");
    }

    #[test]
    fn double_clicking_a_body_picks_it_up_and_a_triad_drag_moves_it() {
        let mut h = boxed();
        h.app.preferences.creative_mode = true;
        h.step(&json!({"call": "ui.view", "params": {"view": "iso"}})).unwrap();
        h.step(&json!({"call": "ui.view", "params": {"view": "fit"}})).unwrap();
        h.settle();
        h.step(&json!({"click": {"world": [10, 10, 10]}, "double": true})).unwrap();
        h.frames(3);
        assert_eq!(h.app.session.selection, vec![Sel::Body { name: "Body1".into() }], "the body is picked up");
        assert!(h.app.dialog.is_none() && crate::auto_tool::triad(&h.app).is_some(), "its triad shows with no window");
        let features = h.app.session.doc.features.len();
        let before = h.app.session.execute("inspect.measure", &json!({})).unwrap()["bodies"][0]["bbox"].clone();
        h.step(&json!({"drag": [{"gizmo": "x"}, {"gizmo": "x", "by": [10.0, 0.0, 0.0]}]})).unwrap();
        h.frames(6);
        h.settle();
        assert!(h.app.dialog.is_none(), "the release applied the move");
        assert_eq!(h.app.session.doc.features.len(), features + 1);
        let after = h.app.session.execute("inspect.measure", &json!({})).unwrap()["bodies"][0]["bbox"].clone();
        assert_ne!(before, after, "the body moved");
    }

    #[test]
    fn without_creative_mode_a_double_click_does_not_move() {
        let mut h = boxed();
        h.step(&json!({"click": {"world": [10, 10, 10]}, "double": true})).unwrap();
        h.frames(3);
        assert!(!h.app.dialog.as_ref().is_some_and(|d| matches!(d.kind, crate::dialogs::Kind::Move { .. })));
        assert!(crate::auto_tool::triad(&h.app).is_none());
    }

    /// A selection that fills the view to its top keeps the pill off the ribbon floating there.
    #[test]
    fn the_pill_of_a_selection_reaching_the_top_stays_off_the_ribbon() {
        let mut h = Harness::new();
        h.app.preferences.creative_mode = true;
        h.app.run("solid.box", json!({"length": 20, "width": 20, "height": 200, "corner": [0, 0, 0]})).unwrap();
        h.settle();
        let body = h.app.session.world_state().unwrap().bodies[0].name.clone();
        h.app.run("select.set", json!({"items": [{"type": "body", "name": body}]})).unwrap();
        h.app.fit_view();
        h.frames(4);
        let pill = crate::scenario::rect_of("creative:selection").expect("the pill shows");
        let ribbon = crate::scenario::rect_of("ribbon:card").expect("the ribbon shows");
        assert!(!pill.intersects(ribbon), "pill {pill:?} over ribbon {ribbon:?}");
    }

    #[test]
    fn nothing_selected_offers_nothing_and_the_pill_stays_away() {
        let mut h = boxed();
        h.app.preferences.creative_mode = true;
        h.app.run("select.clear", json!({})).unwrap();
        assert!(!wanted(&h.app));
    }

    /// A 3 mm cube beside a 300 mm plate: its faces are a few points wide on screen, inside the
    /// reach of their own edges. Its middle pulls the face; an edge of the plate is still an edge.
    #[test]
    fn the_middle_of_a_face_that_is_small_on_screen_pulls_the_face_not_an_edge() {
        let mut h = Harness::new();
        h.app.preferences.creative_mode = true;
        h.app.run("solid.box", json!({"length": 300, "width": 300, "height": 5, "corner": [0, 0, 0]})).unwrap();
        h.app.run("solid.box", json!({"length": 5, "width": 5, "height": 5, "corner": [-40, 100, 0], "operation": "new_body"})).unwrap();
        for view in ["top", "fit"] {
            h.step(&json!({"call": "ui.view", "params": {"view": view}})).unwrap();
        }
        h.settle();
        let proj = crate::viewport::projection(&h.app, h.app.viewport.rect.unwrap());
        let on_screen = |x: f64, y: f64| proj.to_screen(cad_values::Vec3::new(x, y, 5.0)).unwrap();
        let small = |h: &Harness, at: egui::Pos2| {
            let hits = crate::viewport::pick(&h.app, &proj, at);
            crate::drag_fillet::small_face(&h.app, &proj, at, &hits).map(|(_, sel)| sel)
        };
        let width = on_screen(-35.0, 100.0).x - on_screen(-40.0, 100.0).x;
        assert!(width > 4.0 && width < 36.0, "the cube is small on screen: {width}");
        assert!(matches!(small(&h, on_screen(-37.5, 102.5)), Some(Sel::Face { body, .. }) if body == "Body2"), "its middle is the face");
        assert_eq!(small(&h, on_screen(-40.0, 102.5)), None, "its side is an edge");
        assert_eq!(small(&h, on_screen(1.0, 150.0)), None, "a large face keeps its edges' whole reach");
    }

    #[test]
    fn the_chip_names_the_body_as_the_browser_does() {
        let mut h = boxed();
        h.app.run("select.set", json!({"items": [{"type": "body", "name": "Body1"}]})).unwrap();
        assert_eq!(selection_name(&h.app), crate::i18n::tr_name("Body1"));
    }

    /// The tools of a one-row ribbon wait for a press elsewhere: a finger that lifts leaves no
    /// pointer over them.
    #[test]
    fn the_open_tools_stay_when_the_pointer_leaves_and_close_on_a_press_outside() {
        let mut h = boxed();
        h.app.preferences.creative_mode = true;
        h.app.preferences.ribbon_tabs_only = true;
        h.frames(3);
        h.app.ui.ribbon_open = true;
        h.frames(3);
        let below = h.app.viewport.rect.unwrap().center_bottom() - egui::vec2(0.0, 60.0);
        h.step(&json!({"move": [below.x, below.y]})).unwrap();
        h.frames(3);
        assert!(h.app.ui.ribbon_open, "still open with the pointer elsewhere");
        h.step(&json!({"click": [below.x, below.y]})).unwrap();
        h.frames(3);
        assert!(!h.app.ui.ribbon_open, "a press on the view closes them");
    }
}
