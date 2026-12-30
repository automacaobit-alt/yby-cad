//! The ribbon as a column at the window's left or right edge, in reach of a thumb: the same
//! [`Row`] and [`Tabs`] as the ribbon on top, stacked and scrolled instead of fitted to a width.
//! Every button of a group shows. Dragging scrolls, so a button's place is changed on top.

use super::{
    Action, BUTTON_GAP, BUTTON_HEIGHT, BUTTON_LABEL_PADDING, CARD_INSET, DragPayload, Group, GroupOut, Heading, ICON_BUTTON_HEIGHT, Out, Row,
    TabAction, Tabs, TabsOut, button_lines, draw_button, draw_cell, draw_heading, dropdown_arrow, handle, tab_style,
};
use crate::BackingTooltipExt as _;
use crate::type_face::RichTextExt as _;
use egui::{Rect, Sense, Stroke, pos2, vec2};
use solidcraft_theme::Tokens;

/// The column's width: one button with its label, and the card's inset on each side.
pub const COLUMN_WIDTH: f32 = 88.0;

/// A button whose label is one line.
const SHORT_BUTTON_HEIGHT: f32 = 51.0;
/// A group's label, over its buttons.
const HEADING_HEIGHT: f32 = 24.0;
const CELLS_ACROSS: usize = 3;
const CELL_HEIGHT: f32 = 26.0;
const GROUP_GAP: f32 = 6.0;
const TAB_HEIGHT: f32 = 28.0;
const TAB_GAP: f32 = 2.0;
/// The most of the column the tabs take before they scroll on their own.
const TABS_SHARE: f32 = 0.4;
/// The room of the arrow that says there is more below.
const MORE_BELOW: f32 = 12.0;

/// There is no scroll bar, so a drag scrolls with a mouse too: a pen can pass for one.
const DRAGGED: egui::scroll_area::ScrollSource =
    egui::scroll_area::ScrollSource { scroll_bar: false, drag: egui::scroll_area::DragScroll::Always, mouse_wheel: true };

/// Where a group's parts go in the column.
struct Stack {
    heading: Rect,
    buttons: Vec<Rect>,
    cells: Vec<Rect>,
    bottom: f32,
}

fn stack(painter: &egui::Painter, row: &Row, group: &Group, left: f32, top: f32, width: f32) -> Stack {
    let heading = Rect::from_min_size(pos2(left, top), vec2(width, HEADING_HEIGHT));
    let mut y = heading.bottom() + 1.0;
    let mut buttons = Vec::with_capacity(group.buttons.len());
    for b in &group.buttons {
        let height = if row.labels {
            let (label, room) = b.split.map_or((b.label, width - BUTTON_LABEL_PADDING), |s| (s.title, width - 16.0));
            if button_lines(painter, label, room).len() > 1 { BUTTON_HEIGHT } else { SHORT_BUTTON_HEIGHT }
        } else {
            ICON_BUTTON_HEIGHT
        };
        buttons.push(Rect::from_min_size(pos2(left, y), vec2(width, height)));
        y += height + BUTTON_GAP;
    }
    let across = (width + BUTTON_GAP) / CELLS_ACROSS as f32;
    let cells = (0..group.cells.len())
        .map(|i| {
            let at = pos2(left + (i % CELLS_ACROSS) as f32 * across, y + (i / CELLS_ACROSS) as f32 * (CELL_HEIGHT + BUTTON_GAP));
            Rect::from_min_size(at, vec2(across - BUTTON_GAP, CELL_HEIGHT))
        })
        .collect();
    y += group.cells.len().div_ceil(CELLS_ACROSS) as f32 * (CELL_HEIGHT + BUTTON_GAP);
    Stack { heading, buttons, cells, bottom: y }
}

fn draw_group(ui: &mut egui::Ui, row: &Row, (gi, group): (usize, &Group), stack: Stack, out: &mut Out) {
    let shown = (group.buttons.len(), !group.cells.is_empty());
    let Heading { response, hot, previewed } = draw_heading(ui, row, (gi, group), stack.heading, shown, out);
    // What is scrolled away has no place on the screen to click or publish.
    for (index, (b, rect)) in group.buttons.iter().zip(&stack.buttons).enumerate() {
        if ui.is_rect_visible(*rect) {
            draw_button(ui, row, (gi, index), b, *rect, Sense::click(), out);
        }
    }
    for (index, (c, rect)) in group.cells.iter().zip(&stack.cells).enumerate() {
        if ui.is_rect_visible(*rect) {
            draw_cell(ui, row, (gi, index), c, (*rect, 18.0), Sense::click(), out);
        }
    }
    let rect = Rect::from_min_max(stack.heading.min, pos2(stack.heading.right(), stack.bottom));
    solidcraft_ui_registry::publish_rect(&handle(row.handles.group, group.key), rect);
    // A command dragged out of a menu onto the group goes to its end.
    if ui.rect_contains_pointer(rect)
        && egui::DragAndDrop::payload::<DragPayload>(ui.ctx()).is_some()
        && ui.input(|input| input.pointer.any_released())
        && let Some(dragged) = egui::DragAndDrop::take_payload::<DragPayload>(ui.ctx())
    {
        out.actions.push(Action::Drop { id: dragged.id.clone(), group: gi, before: None });
    }
    out.groups.push(GroupOut {
        group: gi,
        rect,
        label: stack.heading,
        label_response: response,
        collapsed: group.buttons.is_empty() && group.cells.is_empty() && !group.commands.is_empty(),
        trimmed: false,
        buttons: shown.0,
        cells: shown.1,
        slots: stack.buttons,
        hot: hot && !(row.exit && gi + 1 == row.groups.len()),
        previewed,
    });
}

/// Draws the groups in `rect` one under the other, scrolling when they don't fit. The exit group
/// stays at the bottom, in sight whatever is scrolled.
pub fn show_column(ui: &mut egui::Ui, row: &Row, rect: Rect) -> Out {
    let t = Tokens::get();
    let mut out = Out { actions: Vec::new(), groups: Vec::new(), buttons: Vec::new(), menu_picked: Vec::new(), menu_rows: Vec::new() };
    let painter = ui.painter().clone();
    let inner = rect.shrink2(vec2(CARD_INSET, 0.0));
    let width = inner.width().max(1.0);
    let mut groups: Vec<(usize, &Group)> = row.groups.iter().enumerate().collect();
    let mut tools = inner;
    if row.exit
        && let Some(&(gi, group)) = groups.last()
    {
        let height = stack(&painter, row, group, inner.left(), 0.0, width).bottom + CARD_INSET;
        // In a very low window it scrolls with the others instead.
        if height < inner.height() / 2.0 {
            groups.pop();
            tools.max.y -= height;
            let place = stack(&painter, row, group, inner.left(), tools.bottom(), width);
            painter.line_segment([tools.left_bottom(), tools.right_bottom()], t.tertiary_border(t.border));
            draw_group(ui, row, (gi, group), place, &mut out);
        }
    }
    let mut stacks = Vec::with_capacity(groups.len());
    let mut total = 0.0;
    for (gi, group) in groups {
        let place = stack(&painter, row, group, 0.0, total, width);
        total = place.bottom + GROUP_GAP;
        stacks.push((gi, group, place));
    }
    let overflows = total > tools.height();
    if overflows {
        tools.max.y = (tools.max.y - MORE_BELOW).max(tools.min.y);
    }
    if tools.height() < 1.0 {
        return out;
    }
    // Each tab keeps its own place.
    let salt = ("ribbon_column", row.groups.first().map(|g| g.key.to_owned()));
    let end = ui.scope_builder(egui::UiBuilder::new().max_rect(tools), |ui| {
        ui.set_clip_rect(ui.clip_rect().intersect(tools));
        egui::ScrollArea::vertical()
            .id_salt(salt)
            .auto_shrink([false, false])
            .min_scrolled_height(0.0)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .scroll_source(DRAGGED)
            .show(ui, |ui| {
                let (all, _) = ui.allocate_exact_size(vec2(width, total), Sense::hover());
                let by = all.min.to_vec2();
                for (gi, group, mut place) in stacks {
                    place.heading = place.heading.translate(by);
                    place.bottom += by.y;
                    for part in place.buttons.iter_mut().chain(&mut place.cells) {
                        *part = part.translate(by);
                    }
                    draw_group(ui, row, (gi, group), place, &mut out);
                }
                all.bottom()
            })
            .inner
    });
    if overflows && end.inner > tools.bottom() + 1.0 {
        dropdown_arrow(&painter, pos2(tools.center().x, tools.bottom() + MORE_BELOW / 2.0), t.text_dim);
        solidcraft_ui_registry::publish_handle("ribbon:more_below", pos2(tools.center().x, tools.bottom() + MORE_BELOW / 2.0));
    }
    // As on top, where the exit group is the last one drawn.
    out.groups.sort_by_key(|g| g.group);
    out
}

/// Draws the tab row's parts from the top of `rect` down: the search field's place and the +
/// button side by side, then the tabs. Returns what was chosen and where the tools start.
pub fn tabs_column(ui: &mut egui::Ui, data: &Tabs, rect: Rect) -> (TabsOut, f32) {
    let t = Tokens::get();
    let h = &data.handles;
    let inner = Rect::from_min_max(rect.min + vec2(CARD_INSET, CARD_INSET), pos2(rect.right() - CARD_INSET, rect.bottom()));
    let mut actions = Vec::new();
    let mut top = inner.top();
    let add = data.add.map(|tip| {
        let size = vec2(TAB_HEIGHT, TAB_HEIGHT);
        let at = if data.search_width > 0.0 { inner.right() - size.x } else { inner.center().x - size.x / 2.0 };
        (Rect::from_min_size(pos2(at, top), size), tip)
    });
    let search_right = add.map_or(inner.right(), |(rect, _)| rect.left() - TAB_GAP);
    let search = Rect::from_min_max(inner.min, pos2(if data.search_width > 0.0 { search_right } else { inner.left() }, top + TAB_HEIGHT));
    if let Some((rect, tip)) = add {
        if (data.menu_open_from)(rect) && !ui.rect_contains_pointer(rect) {
            ui.painter().rect_filled(rect, t.control_radius, t.hover);
        }
        let response = crate::quiet_icon_button_at(ui, rect, "plus", tip);
        solidcraft_ui_registry::publish_target(h.add, rect);
        if response.clicked() {
            response.surrender_focus();
            actions.push(TabAction::Add { rect });
        }
    }
    if add.is_some() || data.search_width > 0.0 {
        top += TAB_HEIGHT + CARD_INSET;
    }
    let total = data.tabs.len() as f32 * (TAB_HEIGHT + TAB_GAP);
    let list = Rect::from_min_size(pos2(inner.left(), top), vec2(inner.width(), total.min(rect.height() * TABS_SHARE)));
    let corner = if data.floating { t.radius_sm } else { t.control_radius.saturating_sub(1) };
    let changed = ui.ctx().data_mut(|d| {
        let id = ui.scope_id().with("visible_column_tab");
        let changed = d.get_temp::<String>(id).as_deref() != Some(data.active);
        d.insert_temp(id, data.active.to_owned());
        changed
    });
    ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
        ui.set_clip_rect(ui.clip_rect().intersect(list));
        egui::ScrollArea::vertical()
            .id_salt("ribbon_column_tabs")
            .animated(false)
            .auto_shrink([false, false])
            .min_scrolled_height(0.0)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .scroll_source(DRAGGED)
            .show(ui, |ui| {
                let (all, _) = ui.allocate_exact_size(vec2(list.width(), total), Sense::hover());
                for (index, tab) in data.tabs.iter().enumerate() {
                    let at = all.min + vec2(0.0, index as f32 * (TAB_HEIGHT + TAB_GAP));
                    let place = Rect::from_min_size(at, vec2(all.width(), TAB_HEIGHT));
                    let active = data.active == tab.id;
                    if active && changed {
                        ui.scroll_to_rect(place, Some(egui::Align::Center));
                    }
                    let response = ui.interact(place, ui.scope_id().with(("tab", tab.id)), Sense::click());
                    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tab.label));
                    let style = tab_style(&t, tab.accent, tab.contextual, active, response.hovered());
                    ui.painter().rect(place, corner, style.fill, Stroke::new(1.0, style.outline), egui::StrokeKind::Inside);
                    let label = egui::RichText::new(tab.label).size(t.font_button).color(style.ink);
                    let label = if active || tab.contextual { label.semibold() } else { label };
                    let galley = egui::WidgetText::from(label).into_galley(
                        ui,
                        Some(egui::TextWrapMode::Truncate),
                        (place.width() - 2.0 * CARD_INSET).max(1.0),
                        egui::TextStyle::Button,
                    );
                    let cut = galley.elided;
                    super::galley_at(ui, place.center(), galley, style.ink);
                    if ui.clip_rect().contains(place.center()) {
                        solidcraft_ui_registry::publish_target(&handle(h.tab, tab.id), place);
                        solidcraft_ui_registry::publish_rect(&handle(h.tab_rect, tab.id), place.intersect(ui.clip_rect()));
                        for alias in tab.aliases {
                            solidcraft_ui_registry::publish_handle(&handle(h.tab, alias), place.center());
                        }
                    }
                    if response.clicked() {
                        actions.push(TabAction::Select { index, already: active });
                    }
                    if response.secondary_clicked() {
                        actions.push(TabAction::Menu { at: response.interact_pointer_pos().unwrap_or(place.left_bottom()) });
                    }
                    if cut {
                        response.backing_on_hover_text(tab.label);
                    }
                }
            });
    });
    let line = list.bottom() + 1.0;
    t.secondary_line(ui.painter(), [pos2(inner.left(), line), pos2(inner.right(), line)], t.toolbar.lerp_to_gamma(t.border, 0.5));
    (TabsOut { actions, search }, line + 2.0)
}
