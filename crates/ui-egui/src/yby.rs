//! What YBY CAD sets up over SolidCraft's own defaults when the app starts: modelling by pulling
//! is always on, and the screen starts empty round the model: the ribbon is one row of tabs whose
//! tools open on a click, and the Browser, which holds the history too, opens from its button in
//! the title bar. Nothing is removed: a hidden tab or button comes back from the ribbon's and the
//! title bar's own menus, and Search commands finds every command.

use serde_json::json;
use solidcraft_engine::geom::cell::Projection;

use crate::SolveApp;
use crate::ui_kit::app_bar_items::Preset;

/// The program's name on its windows. The unit tests keep SolidCraft's, so its own tests still
/// hold after a change taken from there.
pub const NAME: &str = if cfg!(test) { "SolidCraft" } else { "YBY CAD" };

/// Claude is the only assistant offered; one the person already added still works. The unit tests
/// keep SolidCraft's list.
pub const ONLY_CLAUDE: bool = !cfg!(test);

/// Whether the known coding agent `id` is offered.
pub fn offers_agent(id: &str) -> bool {
    !ONLY_CLAUDE || id == "claude"
}

/// Whether the program connects itself to the AI app `id` on this computer.
pub fn offers_client(id: &str) -> bool {
    !ONLY_CLAUDE || is_claude_app(id)
}

/// Claude's own apps, as `agent_setup` names them.
fn is_claude_app(id: &str) -> bool {
    matches!(id, "claude-desktop" | "claude-code")
}

/// The version of the starting settings. Raise it to give everyone a new one, once.
pub const SCREEN: u32 = 4;

/// The version whose settings laid out the present screen: from it on, the screen is the person's.
const LAID_OUT: u32 = 2;

/// The version that set new drawings in first angle.
const FIRST_ANGLE: u32 = 3;

/// The ribbon tabs the starting screen leaves out.
const HIDDEN_TABS: [&str; 5] = ["SURFACE", "ANNOTATE", "MANAGE", "SHEET METAL", "WELDMENTS"];

/// The tab for joints and motion, which the first starting screens left out.
const ASSEMBLE: &str = "ASSEMBLE";

/// The buttons of the ribbon panels that differ from SolidCraft's.
const PANELS: [(&str, &[&str]); 3] = [
    ("DESIGN/MODEL/CONFIGURE", &["parameters.change"]),
    ("DESIGN/MODEL/CONSTRUCT", &[]),
    ("DESIGN/MODEL/MODIFY", &["solid.fillet", "solid.shell", "solid.combine"]),
];

/// The MODIFY buttons of the first starting screen, replaced where they were left as they came.
const FIRST_MODIFY: [&str; 5] = ["solid.fillet", "solid.chamfer", "solid.shell", "solid.press_pull", "solid.combine"];

/// The buttons under the model: fit, home and how the model is drawn. The pointer and the wheel
/// turn, move and zoom the view.
const VIEW_BUTTONS: [&str; 4] = ["fit", "home", "separator", "visual_style"];

/// The version of what a phone or a tablet adds to the starting screen. Raise it to add more, once.
const TOUCH_SCREEN: u32 = 1;

/// How much larger than SolidCraft's the controls and texts are, for a finger or a pen.
const SCALE: f32 = 1.15;

/// The logo's orange, as the hue and vividness of the light and dark themes' accent.
const ACCENT: (f32, f32) = (55.0, 85.0);

/// A page lower than this, as on a phone held sideways, has little room for tiles.
const LOW_PAGE: f32 = 480.0;

/// The command of the title bar's Browser button.
const BROWSER: &str = "view.browser";

/// Set the app up once its saved settings are read. The starting screen is applied one time, so
/// what the person changes afterwards stays.
pub fn start(app: &mut SolveApp) {
    app.preferences.creative_mode = true;
    let had = app.preferences.yby_screen;
    if had >= SCREEN {
        return;
    }
    app.preferences.yby_screen = SCREEN;
    if had < FIRST_ANGLE {
        // New drawings are in first angle, as Brazilian drawings usually are.
        app.preferences.default_projection = Projection::First;
    }
    crate::workspace::set_tab_shown(app, ASSEMBLE, true);
    if had >= LAID_OUT {
        return;
    }
    for tab in HIDDEN_TABS {
        crate::workspace::set_tab_shown(app, tab, false);
    }
    // Without the links, the bug report and the version, which the Help menu keeps.
    crate::app_bar_custom::preset(app, Preset::Compact);
    for (panel, ids) in PANELS {
        // A panel the person already arranged is left as it is.
        let kept = app.toolbar_custom.panels.get(panel).is_some_and(|now| !now.iter().eq(FIRST_MODIFY.iter()));
        if !kept {
            app.toolbar_custom.panels.insert(panel.to_string(), ids.iter().map(ToString::to_string).collect());
        }
    }
    empty_screen(app);
}

/// On a phone or a tablet, where a finger is the main pointer: fingers turn, move and zoom the
/// view, unless the person chose otherwise. Call it after [`start`].
pub fn start_touch(app: &mut SolveApp) {
    app.touch_device = true;
    if app.preferences.yby_touch_screen < TOUCH_SCREEN {
        app.preferences.yby_touch_screen = TOUCH_SCREEN;
        add_select_area(app);
    }
    if app.preferences.touchscreen_navigation_set_by_user {
        return;
    }
    app.preferences.touchscreen_navigation = true;
    // Not a change the person made.
    app.touch_nav_seen = Some(true);
}

/// Select Area first on the bar under the model: a finger's plain drag turns the view, so a
/// selection box needs a button. A person's full bar is left as it is.
fn add_select_area(app: &mut SolveApp) {
    use crate::navigation_slots::SELECT_AREA;
    let slots = &mut app.preferences.navigation_bar.slots;
    if slots.iter().any(|id| id == SELECT_AREA) || slots.len() + 2 > crate::navigation_bar::MAX_SLOTS {
        return;
    }
    slots.splice(0..0, [SELECT_AREA.to_string(), "separator".to_string()]);
}

/// `keys`, a shortcut named beside a button: nothing on a phone or a tablet, which has no keyboard.
pub fn shortcut(app: &SolveApp, keys: String) -> String {
    if app.touch_device { String::new() } else { keys }
}

/// Whether the Start page, `size` large, shows only its main tiles: on a phone, held either way.
pub fn small_page(app: &SolveApp, size: egui::Vec2) -> bool {
    app.preferences.yby_screen > 0 && (crate::start_page::is_narrow(size.x) || size.y < LOW_PAGE)
}

/// The tools, the Browser and the history out of the way until they are asked for, with larger
/// controls in the logo's colour. A size, a bar or a colour the person chose is kept.
fn empty_screen(app: &mut SolveApp) {
    app.preferences.ribbon_tabs_only = true;
    app.preferences.history_in_browser = true;
    app.ui.show_browser = false;
    if app.panel_runtime().is_some() {
        crate::browser::close_shared_panel(app, "browser");
    } else {
        app.browser_starts_closed = true;
    }
    crate::app_bar_custom::add_command_before(app, BROWSER, "home");
    if (app.preferences.ui_scale - 1.0).abs() < 1e-3 {
        app.preferences.ui_scale = SCALE;
    }
    let bar = crate::navigation_bar::NavigationBar::default();
    if app.preferences.navigation_bar == bar {
        app.preferences.navigation_bar.slots = VIEW_BUTTONS.iter().map(ToString::to_string).collect();
    }
    for theme in ["light", "dark"] {
        let options = app.preferences.theme_options.entry(theme.to_string()).or_default();
        options.entry("accent".into()).or_insert_with(|| json!({"hue": ACCENT.0, "vividness": ACCENT.1}));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::Harness;

    #[test]
    fn the_first_start_turns_pulling_on_and_leaves_five_tabs() {
        let mut h = Harness::new();
        start(&mut h.app);
        assert!(crate::creative_mode::on(&h.app));
        assert_eq!(crate::workspace::visible_tabs(&h.app), ["MODEL", "ASSEMBLE", "INSERT", "INSPECT", "VIEW"]);
        for (panel, ids) in PANELS {
            assert!(ids.iter().all(|id| solidcraft_engine::find_command(id).is_some()), "{panel}: {ids:?}");
        }
    }

    #[test]
    fn the_first_start_leaves_the_model_alone_on_screen_and_a_button_brings_the_browser() {
        let mut h = Harness::new();
        start(&mut h.app);
        h.settle();
        assert!(h.app.preferences.ribbon_tabs_only && h.app.preferences.history_in_browser);
        assert!(!crate::browser::panel_open(&h.app), "the Browser waits for its button");
        assert!(VIEW_BUTTONS.iter().all(|id| *id == "separator" || crate::navigation_bar::find(id).is_some()));
        let bar = &h.app.toolbar_custom.app_bar.items;
        let at = |id: &str| bar.iter().position(|item| item.id == id && item.shown);
        let button = at("quick:view.browser").expect("the Browser's button");
        assert!(at("home").is_some_and(|home| button < home), "beside Home: {bar:?}");
        h.app.start(BROWSER);
        h.settle();
        assert!(crate::browser::panel_open(&h.app), "the button opens it");
        h.app.start(BROWSER);
        h.settle();
        assert!(!crate::browser::panel_open(&h.app), "and closes it");
    }

    #[test]
    fn fingers_move_the_view_on_a_touchscreen_unless_the_person_turned_that_off() {
        let mut h = Harness::new();
        start(&mut h.app);
        assert!(!h.app.preferences.touchscreen_navigation, "a PC starts without it");
        start_touch(&mut h.app);
        h.settle();
        assert!(h.app.preferences.touchscreen_navigation);
        assert!(!h.app.preferences.touchscreen_navigation_set_by_user, "it is not the person's choice");
        h.app.preferences.touchscreen_navigation = false;
        h.app.preferences.touchscreen_navigation_set_by_user = true;
        start_touch(&mut h.app);
        assert!(!h.app.preferences.touchscreen_navigation, "their choice stays");
    }

    #[test]
    fn a_touch_device_gets_the_select_area_button_once() {
        let slots = |h: &Harness| h.app.preferences.navigation_bar.slots.clone();
        let mut h = Harness::new();
        start(&mut h.app);
        assert_eq!(slots(&h), VIEW_BUTTONS, "a PC's bar has no need of it");
        start_touch(&mut h.app);
        assert_eq!(slots(&h), ["select_area", "separator", "fit", "home", "separator", "visual_style"]);
        h.app.preferences.navigation_bar.slots.remove(0);
        let saved = h.app.prefs();
        let mut next = Harness::new();
        next.app.load_prefs(&saved);
        start_touch(&mut next.app);
        assert!(!slots(&next).iter().any(|id| id == "select_area"), "taken off by the person, it stays off");
    }

    #[test]
    fn only_claudes_apps_are_connected() {
        let clients = solidcraft_engine::agent_setup::CLIENTS;
        assert_eq!(clients.iter().filter(|id| is_claude_app(id)).count(), 2, "{clients:?}");
    }

    #[test]
    fn a_touch_device_names_no_shortcuts_in_the_file_menu() {
        let mut h = Harness::new();
        let keys = |app: &SolveApp| crate::toolbar::file_rows(app).iter().filter(|row| !row.shortcut.is_empty()).count();
        assert!(keys(&h.app) > 0);
        start_touch(&mut h.app);
        assert_eq!(keys(&h.app), 0);
    }

    /// The panels' saved layout is read after `start`, and has the Browser open.
    #[test]
    fn a_saved_layout_with_the_browser_open_starts_closed_once() {
        let mut h = Harness::new();
        h.frames(2);
        crate::browser::reveal_shared_panel(&mut h.app, "browser");
        assert!(crate::browser::panel_open(&h.app));
        h.app.disable_panel_runtime().unwrap();
        start(&mut h.app);
        h.settle();
        assert!(h.app.panel_runtime().is_some() && !crate::browser::panel_open(&h.app));
        h.app.start(BROWSER);
        h.settle();
        h.app.disable_panel_runtime().unwrap();
        start(&mut h.app);
        h.settle();
        assert!(crate::browser::panel_open(&h.app), "opened by the person, it stays open at the next start");
    }

    #[test]
    fn a_screen_from_the_first_version_gets_the_new_one_and_keeps_what_was_chosen() {
        let mut h = Harness::new();
        h.app.preferences.yby_screen = 1;
        h.app.preferences.ui_scale = 1.4;
        h.app.preferences.theme_options.entry("dark".into()).or_default().insert("accent".into(), json!({"hue": 200.0, "vividness": 50.0}));
        let panels = &mut h.app.toolbar_custom.panels;
        panels.insert("DESIGN/MODEL/MODIFY".into(), FIRST_MODIFY.iter().map(ToString::to_string).collect());
        panels.insert("DESIGN/MODEL/CONSTRUCT".into(), vec!["construct.plane.offset".into()]);
        start(&mut h.app);
        assert_eq!(h.app.preferences.yby_screen, SCREEN);
        assert_eq!(h.app.preferences.ui_scale, 1.4);
        assert_eq!(h.app.preferences.theme_options["dark"]["accent"]["hue"], 200.0);
        assert_eq!(h.app.toolbar_custom.panels["DESIGN/MODEL/MODIFY"], ["solid.fillet", "solid.shell", "solid.combine"]);
        assert_eq!(h.app.toolbar_custom.panels["DESIGN/MODEL/CONSTRUCT"], ["construct.plane.offset"]);
    }

    #[test]
    fn a_later_start_keeps_the_persons_screen_but_pulling_stays_on() {
        let mut h = Harness::new();
        start(&mut h.app);
        crate::workspace::set_tab_shown(&mut h.app, "SURFACE", true);
        h.app.preferences.creative_mode = false;
        let saved = h.app.prefs();
        let mut next = Harness::new();
        next.app.load_prefs(&saved);
        start(&mut next.app);
        assert!(crate::workspace::tab_turned_on(&next.app, "SURFACE"));
        assert!(!crate::workspace::tab_turned_on(&next.app, "ANNOTATE"));
        assert!(crate::creative_mode::on(&next.app));
    }

    /// Settings from the version before get first-angle drawings, once, and keep their screen.
    #[test]
    fn new_drawings_start_in_first_angle_and_the_persons_choice_stays() {
        let mut h = Harness::new();
        h.app.preferences.yby_screen = LAID_OUT;
        h.app.preferences.ribbon_tabs_only = false;
        start(&mut h.app);
        assert!(!h.app.preferences.ribbon_tabs_only, "the screen is left as it is");
        h.app.run("solid.box", json!({"length": 40, "width": 30, "height": 10})).unwrap();
        h.app.run("drawing.create", json!({"standard_views": true})).unwrap();
        assert_eq!(h.app.session.drawing("test").unwrap().projection, Projection::First);
        h.app.preferences.default_projection = Projection::Third;
        start(&mut h.app);
        assert_eq!(h.app.preferences.default_projection, Projection::Third);
    }

    /// Settings from the version before get the Assemble tab, once, and keep their projection.
    #[test]
    fn the_assemble_tab_comes_back_once_and_the_persons_choice_stays() {
        let mut h = Harness::new();
        h.app.preferences.yby_screen = FIRST_ANGLE;
        h.app.preferences.default_projection = Projection::Third;
        crate::workspace::set_tab_shown(&mut h.app, ASSEMBLE, false);
        start(&mut h.app);
        assert!(crate::workspace::tab_turned_on(&h.app, ASSEMBLE));
        assert_eq!(h.app.preferences.default_projection, Projection::Third);
        crate::workspace::set_tab_shown(&mut h.app, ASSEMBLE, false);
        start(&mut h.app);
        assert!(!crate::workspace::tab_turned_on(&h.app, ASSEMBLE), "hidden by the person, it stays hidden");
    }
}
