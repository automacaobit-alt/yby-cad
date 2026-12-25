//! The step-by-step guide: a small window beside the model that walks through how the open design
//! was made, one history step at a time. It shows the design's own measures, each step's name and
//! values, and how to do that kind of step by hand; Watch plays the steps by itself. The step shown
//! is always the one the history marker stands at, so moving the marker elsewhere moves the guide.

use egui::{Align2, vec2};
use serde_json::json;
use solidcraft_engine::doc::expr::{self, Kind};
use solidcraft_engine::doc::{DocError, Document, FeatureKind, Operation, display_units, sheet::compact_number};
use solidcraft_engine::schema::edit::PlaybackAction;

use crate::SolveApp;
use crate::ui_kit::{self, PairButton, Text};

/// Seconds a step stays up while the guide plays: enough to read it.
pub(crate) const READING_SECONDS: f64 = 4.0;

/// How many values a page lists before it stops.
const VALUES: usize = 9;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Page {
    /// The finished part and its measures.
    #[default]
    Start,
    /// The step the history marker stands at.
    Step,
    /// What to try next.
    End,
}

/// The guide, open for one design tab.
#[derive(Default)]
pub struct Guide {
    tab: Option<u64>,
    page: Page,
}

/// Whether the guide shows for the design in front.
pub(crate) fn is_open(app: &SolveApp) -> bool {
    app.step_guide.tab == Some(app.docs.current_tab())
}

/// Open the guide at its first page, or close it. Leaving out `visible` switches it.
pub(crate) fn set_open(app: &mut SolveApp, visible: Option<bool>) {
    let tab = visible.unwrap_or(!is_open(app)).then(|| app.docs.current_tab());
    app.step_guide = Guide { tab, page: Page::Start };
}

/// How to do a step by hand: the id of its text.
fn how(kind: &FeatureKind) -> &'static str {
    match kind {
        FeatureKind::Sketch { .. } => "guide.how.sketch",
        FeatureKind::Extrude { operation: Operation::Cut, .. } => "guide.how.cut",
        FeatureKind::Extrude { .. } => "guide.how.pull",
        FeatureKind::Fillet { .. } => "guide.how.fillet",
        FeatureKind::Chamfer { .. } => "guide.how.chamfer",
        FeatureKind::Box { .. } | FeatureKind::Cylinder { .. } | FeatureKind::Sphere { .. } | FeatureKind::Cone { .. } => "guide.how.shape",
        FeatureKind::Pattern { .. } => "guide.how.pattern",
        FeatureKind::Mirror { .. } => "guide.how.mirror",
        FeatureKind::Combine { .. } => "guide.how.combine",
        FeatureKind::CellGrid { .. } => "guide.how.cells",
        FeatureKind::Hole { .. } => "guide.how.hole",
        FeatureKind::Shell { .. } => "guide.how.shell",
        _ => "guide.how.other",
    }
}

/// What a page says: its heading, its text and the values under it.
struct Content {
    heading: String,
    text: String,
    values: Vec<String>,
}

/// What an expression that reads the design's measures comes to, such as `70 mm` for `wide`.
fn worked_out(doc: &Document, expression: &str) -> Option<String> {
    let (values, _) = doc.param_values();
    let reads = std::cell::Cell::new(false);
    let value = expr::eval_with(expression, &|name| {
        reads.set(true);
        values.get(name).copied().ok_or_else(|| DocError::Expr(name.to_owned()))
    })
    .ok()?;
    let number = |v: f64| compact_number(v, 2);
    if !reads.get() {
        return None;
    }
    match value.kind()? {
        Kind::Length => {
            let (scale, unit) = display_units::unit_scale(&doc.units);
            Some(format!("{} {unit}", number(value.v * scale)))
        }
        Kind::Angle => Some(format!("{}°", number(value.v.to_degrees()))),
        Kind::Unitless => Some(number(value.v)),
        _ => None,
    }
}

fn content(app: &SolveApp) -> Content {
    let doc = &app.session.doc;
    let count = doc.features.len();
    let at = doc.marker.unwrap_or(count).min(count);
    let step = at.checked_sub(1).and_then(|i| doc.features.get(i));
    match (app.step_guide.page, step) {
        (Page::Step, Some(feature)) => Content {
            heading: format!("{}: {}", tr!("guide.step", n = &at.to_string(), count = &count.to_string()), feature.name),
            text: solidcraft_ui_text::tr_by_id(how(&feature.kind)).to_owned(),
            values: feature
                .kind
                .inputs()
                .into_iter()
                .filter(|(_, value, _)| !value.is_empty())
                .take(VALUES)
                .map(|(label, value, _)| {
                    let result = worked_out(doc, &value).map(|v| format!(" = {v}")).unwrap_or_default();
                    format!("{}: {value}{result}", solidcraft_ui_text::tr_label(label))
                })
                .collect(),
        },
        (Page::End, _) => {
            let mut text = tr!("guide.end").to_owned();
            if !doc.assembly.joints.is_empty() {
                text.push_str("\n\n");
                text.push_str(tr!("guide.end_joint"));
            }
            Content { heading: tr!("guide.end_title").to_owned(), text, values: Vec::new() }
        }
        _ => Content {
            heading: tr!("guide.start_title").to_owned(),
            text: tr!("guide.start").to_owned(),
            values: doc
                .params
                .iter()
                .filter(|p| !p.model)
                .take(VALUES)
                .map(|p| if p.comment.is_empty() { format!("{} = {}", p.name, p.expr) } else { format!("{} = {} ({})", p.name, p.expr, p.comment) })
                .collect(),
        },
    }
}

/// Move the history marker to just after step `position`.
fn roll_to(app: &mut SolveApp, position: usize) {
    let end = position >= app.session.doc.features.len();
    if let Err(error) = app.run_heavy("timeline.roll_to", if end { json!({}) } else { json!({ "position": position }) }) {
        app.set_status(error, true);
    }
}

/// One page forward or back.
fn turn(app: &mut SolveApp, forward: bool) {
    let count = app.session.doc.features.len();
    let at = app.session.doc.marker.unwrap_or(count).min(count);
    let (page, position) = match (app.step_guide.page, forward) {
        (Page::Start, true) if count > 0 => (Page::Step, 1),
        (Page::Start, _) => return,
        (Page::Step, true) if at >= count => (Page::End, count),
        (Page::Step, true) => (Page::Step, at.saturating_add(1)),
        (Page::Step, false) if at <= 1 => (Page::Start, count),
        (Page::Step, false) => (Page::Step, at.saturating_sub(1)),
        (Page::End, true) => (Page::Start, count),
        (Page::End, false) => (Page::Step, count),
    };
    app.step_guide.page = page;
    if position == at {
        crate::timeline::stop_playback(app);
    } else {
        roll_to(app, position);
    }
}

pub(crate) fn show(app: &mut SolveApp, ctx: &egui::Context) {
    // A sketch and a command's own window need the room and the person's attention.
    if !is_open(app) || app.dialog.is_some() || app.session.active_sketch.is_some() {
        return;
    }
    let playing = app.timeline_playback.is_some();
    if playing {
        app.step_guide.page = Page::Step;
    }
    let page = app.step_guide.page;
    let Content { heading, text, values } = content(app);
    // On the right, under the view cube: clear of the title bar, the Browser and most of the part.
    let corner = ctx.content_rect().right_top() + vec2(-16.0, 190.0);
    let mut row = [false; 3];
    let mut measures = false;
    let closed = ui_kit::Window::new(egui::Id::unique("sc_step_guide"), "help", tr!("guide.title"))
        .placed(Align2::RIGHT_TOP, corner)
        .cards(1.25)
        .fields()
        .keep_open_on_escape()
        .leave_keys_to_view()
        .actions("", "", None)
        .show(ctx, true, |ui| {
            ui_kit::text(ui, &heading, Text::Heading("step_guide"));
            ui_kit::text(ui, &text, Text::Hint("step_guide"));
            if !values.is_empty() {
                ui_kit::text(ui, &values.join("\n"), Text::Note("step_guide_values"));
            }
            let next = match page {
                Page::Start => tr!("guide.begin"),
                Page::Step => tr!("guide.next"),
                Page::End => tr!("guide.again"),
            };
            let play = if playing { tr!("guide.stop") } else { tr!("guide.watch") };
            let button = |key, label| PairButton { key, label, icon: None };
            row = if page == Page::Start {
                let [watch, next] = ui_kit::button_row_in_card(ui, "step_guide", [button("watch", play), button("next", next)]);
                [false, watch, next]
            } else {
                ui_kit::button_row_in_card(ui, "step_guide", [button("back", tr!("guide.back")), button("watch", play), button("next", next)])
            };
            if page != Page::Step {
                [measures] =
                    ui_kit::button_row_in_card(ui, "step_guide_measures", [PairButton { key: "measures", label: tr!("guide.measures"), icon: None }]);
            }
        })
        .0;
    if closed {
        crate::timeline::stop_playback(app);
        set_open(app, Some(false));
        // The part is left whole, not at the step the guide stood at.
        if app.session.doc.marker.is_some() {
            roll_to(app, usize::MAX);
        }
        return;
    }
    match row {
        [true, _, _] => turn(app, false),
        [_, true, _] => {
            if let Err(error) = crate::timeline::request_playback(app, PlaybackAction::Toggle) {
                app.set_status(error, true);
            }
        }
        [_, _, true] => turn(app, true),
        _ if measures => app.start("parameters.change"),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::Harness;

    fn plate(h: &mut Harness) {
        h.app.run("parameters.change", json!({"name": "wide", "expression": "30 mm", "comment": "how wide"})).unwrap();
        h.app.run("solid.box", json!({"length": "wide", "width": 20, "height": 5, "name": "Plate"})).unwrap();
        h.app.run("solid.fillet", json!({"edges": [[0, 0, 2.5]], "radius": 2, "name": "Corner"})).unwrap();
        h.settle();
    }

    #[test]
    fn the_guide_walks_the_history_and_leaves_the_part_whole() {
        let mut h = Harness::new();
        plate(&mut h);
        h.app.run("view.step_guide", json!({"visible": true})).unwrap();
        h.frames(2);
        assert!(is_open(&h.app));
        assert_eq!(content(&h.app).values, ["wide = 30 mm (how wide)"]);

        turn(&mut h.app, true);
        h.settle();
        assert_eq!(h.app.session.doc.marker, Some(1));
        let first = content(&h.app);
        assert!(first.heading.ends_with("Plate"), "{}", first.heading);
        assert!(first.values.iter().any(|v| v.ends_with(": wide = 30 mm")), "{:?}", first.values);

        turn(&mut h.app, true);
        h.settle();
        assert!(content(&h.app).heading.ends_with("Corner"));
        turn(&mut h.app, true);
        assert_eq!(h.app.step_guide.page, Page::End);
        turn(&mut h.app, false);
        turn(&mut h.app, false);
        h.settle();
        assert!(content(&h.app).heading.ends_with("Plate"));
        turn(&mut h.app, false);
        h.settle();
        assert_eq!(h.app.step_guide.page, Page::Start);
        assert!(h.app.session.doc.marker.is_none_or(|m| m >= 2), "the first page shows the whole part");

        h.app.run("view.step_guide", json!({})).unwrap();
        assert!(!is_open(&h.app));
    }

    #[test]
    fn the_guide_opens_on_the_right_clear_of_the_title_bar_and_the_browser() {
        let mut h = Harness::new();
        plate(&mut h);
        h.call("ui.resize", json!({"width": 1200, "height": 700}));
        h.app.run("view.step_guide", json!({"visible": true})).unwrap();
        h.frames(5);
        let window = crate::scenario::rect_of("dialog:window").unwrap();
        assert!((window.right() - 1184.0).abs() < 2.0 && (window.top() - 190.0).abs() < 2.0, "{window:?}");
        // The next page is another height: the window stays where it is.
        turn(&mut h.app, true);
        h.settle();
        h.frames(3);
        let next = crate::scenario::rect_of("dialog:window").unwrap();
        assert!((next.right_top() - window.right_top()).length() < 2.0, "{window:?} then {next:?}");
    }

    #[test]
    fn a_model_part_opens_with_its_guide_and_a_plain_sample_without_it() {
        let samples = solidcraft_engine::sample::samples();
        let guided = samples.iter().position(|s| s.guided).unwrap();
        for (index, open) in [(guided, true), (0, false)] {
            let mut h = Harness::new();
            h.app.home.keep_sample(index, solidcraft_engine_app::session());
            crate::home::open_sample(&mut h.app, index);
            h.frames(2);
            assert_eq!(is_open(&h.app), open, "{}", samples[index].name);
            assert_eq!(h.app.session.doc.name, solidcraft_ui_text::tr_label(samples[index].name));
        }
    }
}
