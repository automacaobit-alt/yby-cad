//! The chat as a browser and the Android app show it: one conversation with Claude, made for a
//! narrow panel and fingers. It draws the same conversation as the desktop's panel and asks for
//! the same [`PanelAction`]s; what only a computer has (other agents, files, a window of its own)
//! is left out.

use egui::{Align, Layout, RichText};
use solidcraft_theme::Tokens;

use super::backend::ToolStatus;
use super::panel::{PanelAction, PanelView};
use super::{AgentChat, Item, State, times};
use crate::ui_kit::{self, BackingTooltipExt as _, Container, Edge, Surface};

/// The box the message is typed in.
fn input_id() -> egui::Id {
    egui::Id::unique("sc_agent_chat_input")
}

pub(super) fn show(chat: &mut AgentChat, view: &PanelView, ui: &mut egui::Ui) {
    let top = ui.cursor().top();
    if !view.has_key {
        egui::ScrollArea::vertical().id_salt("sc_web_ai_setup").auto_shrink([false, false]).show(ui, |ui| setup(chat, ui));
        chat.report.extent = Some((ui.layer_id(), top, ui.min_rect().height()));
        return;
    }
    header(chat, ui);
    let head = ui.cursor().top() - top;
    let composer = composer(chat, view, ui);
    let t = Tokens::get();
    let transcript =
        egui::ScrollArea::vertical().id_salt("sc_agent_chat_scroll").min_scrolled_height(0.0).auto_shrink([false, false]).stick_to_bottom(true).show(
            ui,
            |ui| {
                egui::Frame::NONE.inner_margin(egui::Margin::same(t.space_12 as i8)).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = t.space_10;
                    conversation(chat, view, ui);
                });
            },
        );
    solidcraft_ui_registry::publish_rect("agent_chat:conversation", transcript.inner_rect);
    chat.report.extent = Some((ui.layer_id(), top, head + composer + transcript.content_size.y));
}

/// No key yet: what it is for, and the one button that asks for it.
fn setup(chat: &mut AgentChat, ui: &mut egui::Ui) {
    let t = Tokens::get();
    ui.add_space(t.space_16);
    ui_kit::assistant_empty(ui, tr!("ui.web_ai_title"), tr!("ui.web_ai_about"), |ui| {
        let add = ui_kit::wide_primary_button(ui, tr!("ui.web_ai_add_key"));
        solidcraft_ui_registry::publish_handle("agent_chat:add_key", add.rect.center());
        if add.clicked() {
            chat.actions.push(PanelAction::SetKey);
        }
        for line in [tr!("ui.web_ai_cost"), tr!("ui.web_ai_privacy")] {
            ui.add(egui::Label::new(RichText::new(line).size(t.font_small).color(t.form_dim)).wrap());
        }
        // A key typed wrong, or refused by the phone's store, says so here.
        if let Some(Item::Notice { text, error: true }) = chat.items.last() {
            notice(ui, text, true);
        }
    });
}

/// The model, a new conversation, and the key.
fn header(chat: &mut AgentChat, ui: &mut egui::Ui) {
    let state = chat.state();
    ui_kit::assistant_controls(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            let model = chat.models.iter().find(|m| m.id == chat.model).map_or("Claude", |m| m.name.as_str()).to_owned();
            let mut picked = None;
            ui.add_enabled_ui(state != State::Busy && !chat.models.is_empty(), |ui| {
                let menu = ui_kit::dropdown_menu(ui, "sc_web_ai_model", &model, |ui| {
                    for m in &chat.models {
                        let row = ui_kit::list_picker(ui, &m.id, &m.name, m.id == chat.model).backing_on_hover_text(&m.description);
                        if row.clicked() {
                            picked = Some(m.id.clone());
                        }
                        ui.add(egui::Label::new(RichText::new(&m.description).size(Tokens::get().font_small).color(Tokens::get().text_dim)).wrap());
                    }
                });
                solidcraft_ui_registry::publish_handle("agent_chat:model", menu.rect.center());
            });
            if let Some(model) = picked {
                chat.actions.push(PanelAction::SetModel(model));
            }
            let new = ui_kit::button(ui, tr!("ui.agent_chat_new"), ui_kit::Button::Enabled(!chat.items.is_empty()));
            solidcraft_ui_registry::publish_handle("agent_chat:new", new.rect.center());
            if new.clicked() {
                chat.actions.push(PanelAction::RequestNewChat);
            }
            let key = ui_kit::dropdown_menu(ui, "sc_web_ai_key_menu", tr!("ui.web_ai_key"), |ui| {
                if ui_kit::list_picker(ui, "web_ai_change_key", tr!("ui.web_ai_change_key"), false).clicked() {
                    chat.actions.push(PanelAction::SetKey);
                }
                if ui_kit::list_picker(ui, "web_ai_forget_key", tr!("ui.web_ai_forget_key"), false).clicked() {
                    chat.actions.push(PanelAction::ForgetKey);
                }
            });
            solidcraft_ui_registry::publish_handle("agent_chat:key", key.rect.center());
        });
        if chat.confirm_new {
            ui.add(egui::Label::new(tr!("ui.agent_chat_new_confirm")).wrap());
            ui_kit::assistant_actions(ui, |ui| {
                if ui_kit::primary_button(ui, tr!("ui.agent_chat_new")).clicked() {
                    chat.actions.push(PanelAction::NewChat);
                }
                if ui_kit::button(ui, tr!("ui.cancel"), ui_kit::Button::Normal).clicked() {
                    chat.confirm_new = false;
                }
            });
        }
    });
}

/// The message box at the bottom, with Send, or Stop while Claude works. Its height back.
fn composer(chat: &mut AgentChat, view: &PanelView, ui: &mut egui::Ui) -> f32 {
    let t = Tokens::get();
    let busy = chat.state() == State::Busy;
    let tallest = (ui.available_height() * 0.4).clamp(48.0, 160.0);
    let frame = Container::new(ui.ctx(), Surface::Viewport).edge_frame(egui::Color32::TRANSPARENT);
    let bottom = Container::new(ui.ctx(), Surface::Viewport).edge("sc_agent_chat_composer", Edge::Bottom);
    let drawn = bottom.resizable(false).show_separator_line(false).frame(frame).show(ui, |ui| {
        ui_kit::assistant_composer_footer(ui, |ui| {
            let focused = ui.memory(|m| m.has_focus(input_id()));
            // A keyboard's Enter sends, Shift+Enter is a new line; on a touch screen only the
            // button sends, as its keyboard has no other key for a new line.
            let enter = focused && !view.touch && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
            ui_kit::assistant_composer(ui, focused, |ui| {
                let button = t.control_height + t.space_2;
                let width = (ui.available_width() - button - ui.spacing().item_spacing.x).max(40.0);
                ui.with_layout(Layout::left_to_right(Align::Max), |ui| {
                    ui.allocate_ui(egui::vec2(width, 0.0), |ui| {
                        ui.set_width(width);
                        let area = egui::ScrollArea::vertical().id_salt("sc_agent_chat_input_scroll").max_height(tallest).min_scrolled_height(0.0);
                        let hint = if busy { tr!("ui.web_ai_working") } else { tr!("ui.web_ai_hint") };
                        let text = area.auto_shrink([false, true]).show(ui, |ui| ui_kit::assistant_input(ui, input_id(), &mut chat.input, hint));
                        solidcraft_ui_registry::publish_rect("agent_chat:input", text.inner.rect);
                        chat.report.focus.push(text.inner);
                    });
                    let something = !chat.input.trim().is_empty();
                    let label = if busy { tr!("ui.agent_chat_stop") } else { tr!("ui.agent_chat_send") };
                    let action = ui_kit::assistant_send(ui, busy || something, busy, label);
                    solidcraft_ui_registry::publish_handle("agent_chat:send", action.rect.center());
                    if busy {
                        if action.clicked() {
                            chat.actions.push(PanelAction::Cancel);
                        }
                    } else if something && (enter || action.clicked()) {
                        let text = std::mem::take(&mut chat.input).trim().to_owned();
                        chat.actions.push(PanelAction::Send { text, steer: false });
                    }
                });
            });
        });
    });
    let height = drawn.response.rect.height();
    chat.report.composer_height = Some(height);
    height
}

fn notice(ui: &mut egui::Ui, text: &str, error: bool) {
    let t = Tokens::get();
    ui_kit::assistant_banner(ui, if error { ui_kit::AssistantTone::Error } else { ui_kit::AssistantTone::Neutral }, |ui| {
        ui.add(egui::Label::new(RichText::new(text).color(if error { t.error } else { t.text_dim })).wrap());
    });
}

fn conversation(chat: &mut AgentChat, view: &PanelView, ui: &mut egui::Ui) {
    let t = Tokens::get();
    let mut asked = Vec::new();
    if chat.items.is_empty() {
        ui.add(egui::Label::new(RichText::new(tr!("ui.web_ai_examples")).color(t.text_dim)).wrap());
    }
    for (n, item) in chat.items.iter().enumerate() {
        ui.push_id(("sc_web_ai_item", n), |ui| match item {
            Item::User { text, .. } => {
                ui_kit::assistant_bubble(ui, |ui| super::markdown_view::selectable(ui, egui::Label::new(text).wrap(), false));
            }
            Item::Agent { thought: true, text } => {
                ui.add(egui::Label::new(RichText::new(text).color(t.text_dim).size(t.font_small)).wrap());
            }
            Item::Agent { text, .. } => {
                let shown = ui_kit::assistant_prose(ui, |ui| super::markdown_view::show_with_entities(ui, n, text, false, Some(&view.entity_index)));
                if let Some(entity) = shown.clicked {
                    asked.push(PanelAction::NavigateEntity(entity));
                }
            }
            Item::Tool { title, status, output, .. } => tool(ui, title, *status, output.as_deref()),
            Item::Approval { id, title, tool, answer } => approval(ui, *id, title, tool, *answer, &mut asked),
            Item::Changes { steps, summary, revision, history, undone, .. } => {
                if !summary.is_empty() {
                    ui_kit::assistant_tool_detail(ui, |ui| {
                        ui.set_min_width(ui.available_width().max(0.0));
                        for line in summary {
                            ui.add(egui::Label::new(RichText::new(line).color(t.text_dim).size(t.font_small)).wrap());
                        }
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(tr!("ui.agent_chat_changes", n = &steps.to_string())).color(t.text_dim).size(t.font_caption));
                    if *undone {
                        ui.label(RichText::new(tr!("ui.agent_chat_undone")).color(t.text_dim).size(t.font_caption));
                    } else if revision.same(&view.revision) && view.undo_history.as_ref().is_some_and(|h| history.same(h)) {
                        let undo = ui_kit::button(ui, tr!("ui.agent_chat_undo_changes"), ui_kit::Button::Normal);
                        solidcraft_ui_registry::publish_handle("agent_chat:undo", undo.rect.center());
                        if undo.clicked() {
                            asked.push(PanelAction::UndoChanges(n));
                        }
                    }
                });
            }
            Item::Notice { text, error } => notice(ui, text, *error),
            // Claude over the internet makes no plan and asks nothing of its own.
            Item::Plan(_) | Item::Permission { .. } => {}
        });
    }
    if chat.unfinished.is_some() && chat.state() == State::Ready {
        let go_on = ui_kit::button(ui, tr!("ui.agent_chat_continue"), ui_kit::Button::Normal);
        solidcraft_ui_registry::publish_handle("agent_chat:continue", go_on.rect.center());
        if go_on.clicked() {
            asked.push(PanelAction::Continue);
        }
    }
    if let Some(heard) = chat.heard_at()
        && chat.waiting() == 0
    {
        ui.label(RichText::new(times::thinking(heard, crate::now_ms())).color(t.text_dim).size(t.font_small));
    }
    chat.actions.append(&mut asked);
}

/// One thing Claude did: what, and how it went. Only a failure shows its words.
fn tool(ui: &mut egui::Ui, title: &str, status: Option<ToolStatus>, output: Option<&str>) {
    let t = Tokens::get();
    let mark = match status {
        Some(ToolStatus::Completed) => ui_kit::AssistantToolState::Done,
        Some(ToolStatus::Failed) => ui_kit::AssistantToolState::Failed,
        Some(ToolStatus::InProgress) => ui_kit::AssistantToolState::Running,
        _ => ui_kit::AssistantToolState::Pending,
    };
    ui.horizontal(|ui| {
        ui_kit::assistant_tool_status(ui, mark);
        ui.add(egui::Label::new(RichText::new(title).size(t.font_caption).color(t.text_dim)).truncate());
    });
    if status == Some(ToolStatus::Failed)
        && let Some(why) = output
    {
        ui.add(egui::Label::new(RichText::new(why).size(t.font_small).color(t.text_dim)).truncate());
    }
}

/// Something Claude may only do when the user says yes.
fn approval(ui: &mut egui::Ui, id: u64, title: &str, tool: &str, answer: Option<bool>, asked: &mut Vec<PanelAction>) {
    let t = Tokens::get();
    ui_kit::assistant_approval(ui, tr!("ui.agent_chat_approval"), |ui| {
        ui_kit::assistant_tool_detail(ui, |ui| {
            let words = crate::agent_label::card_title(solidcraft_ui_text::locale(), title);
            ui.add(egui::Label::new(RichText::new(words).size(t.font_caption)).wrap());
        });
        if let Some(allowed) = answer {
            let said = if allowed { tr!("ui.agent_chat_allowed") } else { tr!("ui.agent_chat_denied") };
            ui.label(RichText::new(said).color(t.text_dim));
            return;
        }
        ui_kit::assistant_actions(ui, |ui| {
            let allow = ui_kit::primary_button(ui, tr!("ui.agent_chat_allow_once"));
            let always = ui_kit::button(ui, tr!("ui.ai_always_allow"), ui_kit::Button::Normal)
                .backing_on_hover_text(tr!("ui.ai_always_allow_tip", tool = tool));
            let deny = ui_kit::button(ui, tr!("ui.agent_chat_deny"), ui_kit::Button::Normal);
            solidcraft_ui_registry::publish_handle("agent_chat:allow", allow.rect.center());
            solidcraft_ui_registry::publish_handle("agent_chat:always", always.rect.center());
            solidcraft_ui_registry::publish_handle("agent_chat:deny", deny.rect.center());
            if allow.clicked() {
                asked.push(PanelAction::Approve(id, true));
            }
            if always.clicked() {
                asked.push(PanelAction::ApproveAlways(id));
            }
            if deny.clicked() {
                asked.push(PanelAction::Approve(id, false));
            }
        });
    });
}
