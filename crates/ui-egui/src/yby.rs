//! What YBY CAD sets up over SolidCraft's own defaults when the app starts: modelling by pulling
//! is always on, and the screen starts with the few tools that way of working needs. Nothing is
//! removed: a hidden tab or button comes back from the ribbon's and the title bar's own menus, and
//! Search commands finds every command.

use crate::SolveApp;
use crate::ui_kit::app_bar_items::Preset;

/// The program's name on its windows. The unit tests keep SolidCraft's, so its own tests still
/// hold after a change taken from there.
pub const NAME: &str = if cfg!(test) { "SolidCraft" } else { "YBY CAD" };

/// The version of the starting screen. Raise it to give everyone a new one, once.
pub const SCREEN: u32 = 1;

/// The ribbon tabs the starting screen leaves out.
const HIDDEN_TABS: [&str; 6] = ["SURFACE", "ASSEMBLE", "ANNOTATE", "MANAGE", "SHEET METAL", "WELDMENTS"];

/// The buttons of the ribbon panels that differ from SolidCraft's.
const PANELS: [(&str, &[&str]); 2] = [
    ("DESIGN/MODEL/CONFIGURE", &["parameters.change"]),
    ("DESIGN/MODEL/MODIFY", &["solid.fillet", "solid.chamfer", "solid.shell", "solid.press_pull", "solid.combine"]),
];

/// Set the app up once its saved settings are read. The starting screen is applied one time, so
/// what the person changes afterwards stays.
pub fn start(app: &mut SolveApp) {
    app.preferences.creative_mode = true;
    if app.preferences.yby_screen >= SCREEN {
        return;
    }
    app.preferences.yby_screen = SCREEN;
    for tab in HIDDEN_TABS {
        crate::workspace::set_tab_shown(app, tab, false);
    }
    // Without the links, the bug report and the version, which the Help menu keeps.
    crate::app_bar_custom::preset(app, Preset::Compact);
    for (panel, ids) in PANELS {
        // A panel the person already arranged is left as it is.
        app.toolbar_custom.panels.entry(panel.to_string()).or_insert_with(|| ids.iter().map(ToString::to_string).collect());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::Harness;

    #[test]
    fn the_first_start_turns_pulling_on_and_leaves_four_tabs() {
        let mut h = Harness::new();
        start(&mut h.app);
        assert!(crate::creative_mode::on(&h.app));
        assert_eq!(crate::workspace::visible_tabs(&h.app), ["MODEL", "INSERT", "INSPECT", "VIEW"]);
        for (panel, ids) in PANELS {
            assert!(ids.iter().all(|id| solidcraft_engine::find_command(id).is_some()), "{panel}: {ids:?}");
        }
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
}
