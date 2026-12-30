//! Claude inside the browser and the Android app. There is no process to start and no thread to
//! wait on there, so this backend is a small state machine: [`ChatBackend::poll`] moves it one
//! step whenever something arrived. It asks the Claude API with the user's own key (`fetch`, from
//! [`crate::Services::agent_fetch`]) and runs the tool calls itself, with the same tools and
//! through the same gate as the desktop's agents (`solidcraft-mcp` over the chat's own request
//! channel).
//!
//! The key goes to [`BASE`] and nowhere else. It is read from the host's secret store when the
//! chat connects, and never reaches a log, a message or the model.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

use serde_json::{Value, json};
use solidcraft_engine::io::vfs;
use solidcraft_mcp::{Backend, CallContext, Options};

use super::acp::ModelInfo;
use super::agents::{self, Protocol};
use super::backend::{ChatBackend, Event, HttpRequest, PromptPart, ToolStatus};
use super::messages::*;
use super::{SolveApp, State};
use crate::ControlRequest;
use crate::tickets::{Http, Reply as Answer};

/// The agent's id: its key's name in the secret store and its permissions in Preferences.
pub(super) const AGENT: &str = "claude";
/// Where the requests go. Fixed: the key is sent to no other address.
const BASE: &str = "https://api.anthropic.com";
/// The models offered, the default first: id, name, and what it is for.
const MODELS: [(&str, &str, solidcraft_ui_text::Msg); 3] = [
    ("claude-opus-5-6", "Claude Opus 5.6", msg!("ui.web_ai_model_opus")),
    ("claude-sonnet-5-6", "Claude Sonnet 5.6", msg!("ui.web_ai_model_sonnet")),
    ("claude-haiku-5-5", "Claude Haiku 5.5", msg!("ui.web_ai_model_haiku")),
];
/// Longest answer asked for. The answer comes whole, so it has to arrive before a proxy gives up.
const MAX_ANSWER: u64 = 16_000;
/// Lets the API answer with another model when the asked one declines for safety.
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
/// The largest conversation sent (text and pictures): it is sent again with every step, over a
/// phone's connection.
const MAX_REQUEST: usize = 6 * 1024 * 1024;
/// Messages kept in the conversation.
const MAX_HISTORY: usize = 240;
/// Statuses worth asking again, and how long to wait before each new try.
const BUSY: [u16; 5] = [429, 500, 502, 503, 529];
const RETRY_MS: [f64; 2] = [2_000.0, 6_000.0];
/// Requests to the app one tool call may make.
const MAX_STEPS: usize = 64;
/// The largest side of a picture the model asks for: the browser draws it without the GPU.
const MAX_SIDE: u64 = 1_200;
/// The answer of a call that was stopped.
const CANCELLED: &str = "cancelled by the user";
/// Core tools left out: `run_script` runs a program on a thread, the others are for the desktop.
const LEFT_OUT: [&str; 3] = ["conjure_mode", "pending", "run_script"];

const NOTE: &str = "You run inside SolidCraft on a phone or tablet, or in a browser. Your tools are the ones in \
your tool list, by exactly those names; there is no `run_script` and no `pending`, so use `batch` for several steps. The \
screen is small: answer in the user's language, in a few short sentences, without tables or code. Say what you changed and \
what the user can touch next.";

/// The options the tools run with: the core set, short replies, no tools for other programs.
fn options() -> Options {
    Options { compact: true, core_tools: true, in_app_assistant: true, ..Options::default() }
}

/// The tools offered, as `tools/list` gives them.
fn tools() -> Value {
    let mut list: Vec<Value> = solidcraft_mcp::tool_definitions_with(options())
        .into_iter()
        .filter(|t| t["name"].as_str().is_some_and(|n| solidcraft_mcp::CORE_TOOLS.contains(&n) && !LEFT_OUT.contains(&n)))
        .collect();
    for tool in &mut list {
        let picture = tool["name"] == "screenshot";
        if let Some(fields) = tool.pointer_mut("/inputSchema/properties").and_then(Value::as_object_mut) {
            fields.remove("wait_s");
            if picture {
                fields.remove("path");
                fields.remove("source");
            }
        }
    }
    json!({"tools": list})
}

/// A call's arguments without what cannot be done here: waiting (the page has one thread),
/// writing a picture to a file, and a picture of the window.
fn usable(name: &str, mut args: Value) -> Value {
    if let Some(a) = args.as_object_mut() {
        a.remove("wait_s");
        if name == "screenshot" {
            a.remove("path");
            a.insert("source".into(), json!("model"));
            for side in ["width", "height"] {
                if let Some(n) = a.get(side).and_then(Value::as_u64).filter(|n| *n > MAX_SIDE) {
                    log::debug!("the assistant's picture is drawn smaller than asked ({side} {n})");
                    a.insert(side.into(), json!(MAX_SIDE));
                }
            }
        }
    }
    args
}

/// The app's answer to one request, as the tools read it.
fn read_answer(v: &Value) -> Result<Value, String> {
    if v["ok"].as_bool() == Some(true) {
        return Ok(v.get("result").cloned().unwrap_or(Value::Null));
    }
    Err(v["error"].as_str().map_or_else(|| v["error"].to_string(), str::to_owned))
}

/// The tools ask the app and wait for its answer, which a page's only thread cannot do. So a call
/// runs from its start again after each answer: the answers it already has are given back in
/// order, and the first request without one is kept to be sent.
struct Replay<'a> {
    answers: &'a [Result<Value, String>],
    at: usize,
    missing: Option<(String, Value)>,
}

impl Backend for Replay<'_> {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        if self.missing.is_some() {
            return Err("not asked yet".into());
        }
        let Some(answer) = self.answers.get(self.at) else {
            self.missing = Some((method.to_owned(), params));
            return Err("not asked yet".into());
        };
        self.at += 1;
        let mut answer = answer.clone()?;
        // The picture came in the answer; the tool reads it from the file it named.
        if let Some(png) = answer.as_object_mut().and_then(|a| a.remove("png_base64"))
            && let (Some(png), Some(path)) = (png.as_str(), params["path"].as_str())
        {
            vfs::write(path, &decode_base64_prefix(png, png.len() / 4 * 3)).map_err(|e| e.to_string())?;
        }
        Ok(answer)
    }
    fn has_ui(&self) -> bool {
        true
    }
    fn describe(&self) -> String {
        "SolidCraft".into()
    }
}

/// A request as it is sent to the app: a picture comes back in the answer, not in a file.
fn sendable(method: &str, mut params: Value) -> Value {
    if method == "ui.render"
        && let Some(p) = params.as_object_mut()
    {
        p.remove("path");
        p.insert("inline".into(), json!(true));
    }
    params
}

/// A tool call being run.
struct ToolRun {
    id: String,
    shown: String,
    name: String,
    args: Value,
    answers: Vec<Result<Value, String>>,
    waiting: Option<Receiver<Value>>,
    /// When the request being waited for was sent.
    sent: f64,
}

/// The tool calls of one answer.
struct Round {
    calls: VecDeque<Call>,
    results: Vec<Value>,
    run: Option<ToolRun>,
}

enum Step {
    Idle,
    /// Asked the model.
    Asking(Receiver<Answer>),
    /// Asks again at this time.
    Waiting(f64),
    Running(Round),
}

/// See the module's documentation.
pub(super) struct WebClient {
    fetch: Http,
    key: String,
    model: String,
    note: String,
    app: Sender<ControlRequest>,
    /// Draws a frame soon, so the next step does not wait for one.
    wake: Box<dyn Fn()>,
    tools: Vec<Value>,
    names: Vec<String>,
    history: Vec<Value>,
    step: Step,
    events: Vec<Event>,
    /// Where this message starts in the history.
    start: usize,
    /// Nothing was answered to this message yet.
    first: bool,
    carries_media: bool,
    /// Times the request under way was asked again.
    tries: usize,
    /// This message's earlier reasoning was already left out once after a refusal.
    unbound: bool,
    /// Numbers the tool cards.
    next: u64,
}

impl WebClient {
    pub(super) fn new(fetch: Http, key: String, app: Sender<ControlRequest>, wake: Box<dyn Fn()>) -> Self {
        let list = tools();
        let models = MODELS.iter().map(|(id, name, about)| ModelInfo {
            id: (*id).into(),
            name: (*name).into(),
            description: solidcraft_ui_text::tr(*about).to_string(),
        });
        let default = MODELS[0].0;
        WebClient {
            fetch,
            key,
            model: default.into(),
            note: Self::note(""),
            app,
            wake,
            tools: anthropic_tools(&list),
            names: tool_names(&list),
            history: Vec::new(),
            step: Step::Idle,
            events: vec![
                Event::ToolsAvailable(true),
                Event::Documents(true),
                Event::Models { current: default.into(), available: models.collect() },
                Self::ready(),
            ],
            start: 0,
            first: true,
            carries_media: false,
            tries: 0,
            unbound: false,
            next: 0,
        }
    }

    fn ready() -> Event {
        Event::Ready { agent: "Claude".into(), images: true }
    }

    fn note(instructions: &str) -> String {
        let name = crate::yby::NAME;
        format!("{}\n\n{NOTE} To the user the app is called {name}.", super::acp::system_note(instructions))
    }

    fn end(&mut self, reason: &str) {
        self.step = Step::Idle;
        self.events.push(Event::TurnEnded { reason: reason.into() });
    }

    fn fail(&mut self, error: String) {
        self.events.push(Event::Error(error));
        self.end("error");
    }

    /// Keeps the conversation small enough to send. The reasoning kept in it is only valid with
    /// everything said before it unchanged, so it goes whenever something else does.
    fn trim(&mut self) {
        let mut changed = false;
        for keep in (0..=MAX_HISTORY_IMAGES).rev() {
            if weight(&self.history) <= MAX_REQUEST {
                break;
            }
            changed |= drop_old_views(&mut self.history, keep);
        }
        while self.history.len() > MAX_HISTORY {
            let removed = drop_oldest_turn(&mut self.history);
            if removed == 0 {
                break;
            }
            self.start = self.start.saturating_sub(removed);
            changed = true;
        }
        if changed {
            drop_thinking(&mut self.history);
        }
    }

    fn ask(&mut self) {
        self.trim();
        let mut body = json!({
            "model": self.model,
            "max_tokens": MAX_ANSWER,
            "system": self.note,
            "messages": self.history,
            "tools": self.tools,
            "cache_control": {"type": "ephemeral"},
            "output_config": {"effort": "medium"},
        });
        let mut headers = vec![
            ("Content-Type".to_string(), "application/json".to_string()),
            ("anthropic-version".to_string(), ANTHROPIC_VERSION.to_string()),
            ("anthropic-dangerous-direct-browser-access".to_string(), "true".to_string()),
            ("x-api-key".to_string(), self.key.clone()),
        ];
        // Haiku has no model to fall back to.
        if !self.model.contains("haiku") {
            body["fallbacks"] = json!("default");
            headers.push(("anthropic-beta".to_string(), FALLBACK_BETA.to_string()));
        }
        let (done, answer) = channel();
        let request =
            HttpRequest { method: "POST", url: endpoint(BASE, "messages"), headers, body: Some(body.to_string().into_bytes()), timeout_s: 600 };
        (self.fetch)(request, done);
        self.step = Step::Asking(answer);
    }

    fn answered(&mut self, answer: Answer) {
        let (status, bytes) = match answer {
            Ok(a) => a,
            // No connection for a moment is common on a phone.
            Err(_) if self.try_again() => return,
            Err(e) => return self.fail(tr!("ui.web_ai_no_connection", error = &e)),
        };
        let Ok(body) = serde_json::from_slice::<Value>(&bytes) else {
            if status != 200 && BUSY.contains(&status) && self.try_again() {
                return;
            }
            return self.fail(if status == 200 { tr!("ui.web_ai_bad_answer").to_string() } else { http_error(status, &Value::Null) });
        };
        if status == 200 {
            return self.replied(&body);
        }
        if BUSY.contains(&status) && self.try_again() {
            return;
        }
        let error = http_error(status, &body);
        if context_full(&error) {
            let removed = drop_oldest_turn(&mut self.history);
            if removed == 0 {
                return self.fail(format!("{error}\n{}", tr!("ui.agent_chat_context_full_new_chat")));
            }
            self.start = self.start.saturating_sub(removed);
            drop_thinking(&mut self.history);
            self.events.push(Event::Text { thought: true, text: tr!("ui.agent_chat_context_trimmed").to_owned() });
            return self.ask();
        }
        // The API no longer takes the reasoning kept from before: without it the request is good.
        if status == 400 && !self.unbound && error.to_lowercase().contains("thinking") {
            self.unbound = true;
            drop_thinking(&mut self.history);
            return self.ask();
        }
        if self.first && self.carries_media {
            self.history.truncate(self.start);
            return self.fail(format!("{error} ({})", tr!("ui.ai_media_message_dropped")));
        }
        self.fail(error);
    }

    /// Asks again a little later, a few times.
    fn try_again(&mut self) -> bool {
        let Some(wait) = RETRY_MS.get(self.tries) else { return false };
        self.tries += 1;
        self.step = Step::Waiting(crate::now_ms() + wait);
        true
    }

    fn replied(&mut self, body: &Value) {
        let blocks = |v: &Value| v["content"].as_array().map_or(0, Vec::len);
        let reply = anthropic_reply(body);
        self.first = false;
        self.tries = 0;
        for (thought, text) in reply.text {
            self.events.push(Event::Text { thought, text });
        }
        if let Some(usage) = reply.usage {
            self.events.push(Event::Usage(usage));
        }
        // A declined message would be declined again with every later one: it goes.
        if reply.stop == "refusal" {
            self.history.truncate(self.start);
            return self.end("refusal");
        }
        let kept = blocks(&reply.assistant);
        if kept > 0 {
            self.history.push(reply.assistant);
        }
        if kept != blocks(body) {
            drop_thinking(&mut self.history);
        }
        if reply.calls.is_empty() {
            return self.end(reply.stop);
        }
        self.step = Step::Running(Round { calls: reply.calls.into(), results: Vec::new(), run: None });
    }

    /// One tool call's result, for its card and for the model.
    fn finish(&mut self, results: &mut Vec<Value>, id: &str, shown: String, output: &ToolOutput) {
        self.events.push(Event::Tool {
            id: shown,
            title: None,
            kind: None,
            status: Some(if output.failed { ToolStatus::Failed } else { ToolStatus::Completed }),
            input: None,
            output: Some(output.display_text()),
        });
        results.push(anthropic_tool_result(id, output));
    }

    /// Shows a call's card; the run, or why it does not run.
    fn begin(&mut self, call: Call) -> Result<ToolRun, (String, String, ToolOutput)> {
        self.next += 1;
        let shown = format!("{}-{}", call.id, self.next);
        let args = call.arguments.as_ref().ok().cloned();
        self.events.push(Event::Tool {
            id: shown.clone(),
            title: Some(tool_title(&call.name, args.as_ref().unwrap_or(&Value::Null))),
            kind: Some(String::new()),
            status: Some(ToolStatus::InProgress),
            input: args,
            output: None,
        });
        let args = match call.arguments {
            Err(e) => return Err((call.id, shown, ToolOutput::plain(format!("Not run: {e}"), true))),
            Ok(_) if !self.names.contains(&call.name) => {
                return Err((call.id, shown, ToolOutput::plain(format!("unknown tool `{}`", call.name), true)));
            }
            Ok(args) => usable(&call.name, args),
        };
        Ok(ToolRun { id: call.id, shown, name: call.name, args, answers: Vec::new(), waiting: None, sent: 0.0 })
    }

    /// Moves the tool calls on; false: waiting for the app.
    fn run(&mut self, mut round: Round) -> bool {
        let Some(mut run) = round.run.take() else {
            let Some(call) = round.calls.pop_front() else {
                self.history.push(json!({"role": "user", "content": round.results}));
                self.ask();
                return true;
            };
            match self.begin(call) {
                Ok(run) => round.run = Some(run),
                Err((id, shown, output)) => self.finish(&mut round.results, &id, shown, &output),
            }
            self.step = Step::Running(round);
            return true;
        };
        if let Some(waiting) = run.waiting.take() {
            match waiting.try_recv() {
                Ok(answer) => run.answers.push(read_answer(&answer)),
                Err(TryRecvError::Disconnected) => run.answers.push(Err("the app did not answer".into())),
                Err(TryRecvError::Empty) => {
                    // Most answers come with the next frame; one that waits for the user does not.
                    if crate::now_ms() - run.sent < 1_500.0 {
                        (self.wake)();
                    }
                    run.waiting = Some(waiting);
                    round.run = Some(run);
                    self.step = Step::Running(round);
                    return false;
                }
            }
        }
        let mut replay = Replay { answers: &run.answers, at: 0, missing: None };
        let result = solidcraft_mcp::call_tool_with_context(&mut replay, &run.name, &run.args, options(), &CallContext::default());
        let output = match replay.missing.take() {
            None => extract_tool_output(&result),
            Some(_) if run.answers.len() >= MAX_STEPS => ToolOutput::plain("this call needs too many steps: ask for less at once".into(), true),
            Some((method, params)) => {
                let (request, answer) = ControlRequest::new(&method, sendable(&method, params));
                if self.app.send(request).is_ok() {
                    run.waiting = Some(answer);
                    run.sent = crate::now_ms();
                    (self.wake)();
                } else {
                    run.answers.push(Err("the app did not answer".into()));
                }
                round.run = Some(run);
                self.step = Step::Running(round);
                return true;
            }
        };
        self.finish(&mut round.results, &run.id, run.shown, &output);
        self.step = Step::Running(round);
        true
    }
}

/// The bytes of a conversation's text and pictures.
fn weight(history: &[Value]) -> usize {
    fn text(v: &Value) -> usize {
        match v {
            Value::String(s) => s.len(),
            Value::Array(a) => a.iter().map(text).sum(),
            Value::Object(o) => o.values().map(text).sum(),
            _ => 0,
        }
    }
    history.iter().map(text).sum()
}

impl ChatBackend for WebClient {
    fn poll(&mut self) -> Vec<Event> {
        // Every pass either finishes something or returns; the bound only guards against a mistake.
        for _ in 0..1_000 {
            match std::mem::replace(&mut self.step, Step::Idle) {
                Step::Idle => break,
                Step::Waiting(until) if crate::now_ms() < until => {
                    self.step = Step::Waiting(until);
                    break;
                }
                Step::Waiting(_) => self.ask(),
                Step::Asking(answer) => match answer.try_recv() {
                    Ok(a) => self.answered(a),
                    Err(TryRecvError::Disconnected) => self.answered(Err("the request ended without an answer".into())),
                    Err(TryRecvError::Empty) => {
                        self.step = Step::Asking(answer);
                        break;
                    }
                },
                Step::Running(round) => {
                    if !self.run(round) {
                        break;
                    }
                }
            }
        }
        std::mem::take(&mut self.events)
    }

    fn prompt(&mut self, parts: &[PromptPart]) {
        self.start = self.history.len();
        self.first = true;
        self.tries = 0;
        self.unbound = false;
        self.carries_media = parts.iter().any(|p| !matches!(p, PromptPart::Text(_)));
        self.history.push(user_message(Protocol::Anthropic, parts));
        self.trim();
        let size = weight(self.history.get(self.start..).unwrap_or_default());
        if size > MAX_REQUEST {
            self.history.truncate(self.start);
            let mb = |b: usize| format!("{:.1}", b as f64 / (1024.0 * 1024.0));
            return self.fail(tr!("ui.ai_request_too_big", size = &mb(size), max = &mb(MAX_REQUEST)));
        }
        self.ask();
    }

    fn cancel(&mut self) {
        match std::mem::replace(&mut self.step, Step::Idle) {
            Step::Idle => return,
            // The answer, if one still comes, has nobody waiting for it. A message stopped before
            // any answer is not sent again with the next one.
            Step::Asking(_) | Step::Waiting(_) => {
                if self.history.len() == self.start + 1 {
                    self.history.truncate(self.start);
                }
            }
            // Every call kept in the history needs its result.
            Step::Running(mut round) => {
                let stopped = ToolOutput::plain(CANCELLED.into(), true);
                if let Some(run) = round.run.take() {
                    self.finish(&mut round.results, &run.id, run.shown, &stopped);
                }
                round.results.extend(round.calls.iter().map(|c| anthropic_tool_result(&c.id, &stopped)));
                self.history.push(json!({"role": "user", "content": round.results}));
            }
        }
        self.end("cancelled");
    }

    fn new_session(&mut self) {
        self.step = Step::Idle;
        self.history.clear();
        // The old conversation's last news has no place in the new one, except that it ended.
        self.events.retain(|e| matches!(e, Event::TurnEnded { .. }));
        self.events.push(Self::ready());
    }

    fn set_instructions(&mut self, text: &str) {
        let note = Self::note(text);
        if note != self.note {
            self.note = note;
            drop_thinking(&mut self.history);
        }
    }

    fn answer_permission(&mut self, _key: u64, _option: Option<&str>) {}

    fn authenticate(&mut self, _method: &str) {}

    fn set_model(&mut self, model: &str) {
        if MODELS.iter().any(|(id, ..)| *id == model) {
            self.model = model.to_owned();
        }
    }

    fn shutdown(&mut self, _wait: bool) {
        self.step = Step::Idle;
    }
}

/// Start Claude for the shown conversation, with the key the user saved.
pub fn connect(app: &mut SolveApp, ctx: &egui::Context) {
    super::disconnect(app);
    let refused = |app: &mut SolveApp, why: String| {
        app.agent_chat.notice(why, true);
        app.agent_chat.state = Some(State::Failed);
    };
    let Some(fetch) = app.services.agent_fetch.clone() else {
        return refused(app, tr!("ui.ai_no_http").to_string());
    };
    let key = match app.services.secrets.as_ref().map(|s| s.get(AGENT)) {
        Some(Ok(Some(key))) if !key.is_empty() => key,
        Some(Err(e)) => return refused(app, tr!("ui.ai_keychain_error", error = &e)),
        _ => return refused(app, tr!("ui.web_ai_need_key").to_string()),
    };
    let (requests, received) = channel();
    let frame = ctx.clone();
    let mut client = WebClient::new(fetch, key, requests.clone(), Box::new(move || frame.request_repaint()));
    client.set_instructions(&app.preferences.agent_instructions);
    let chat = &mut app.agent_chat;
    chat.synced_instructions = Some(app.preferences.agent_instructions.clone());
    chat.backend = Some(Box::new(client));
    chat.tools_tx = Some(requests);
    chat.tools_rx = Some(received);
    chat.tools_available = Some(true);
    chat.tools_bridged = true;
    chat.argv.clear();
    chat.running_id = AGENT.into();
    chat.running_endpoint = BASE.into();
    chat.running_kind = Some(agents::Kind::Anthropic);
    chat.modes.clear();
    chat.mode.clear();
    chat.manual_edits = None;
    chat.plan_approved = false;
    chat.models.clear();
    chat.model.clear();
    chat.models_note = None;
    chat.model_revert = None;
    chat.auth.clear();
    chat.auth_status = None;
    chat.agent.clear();
    chat.usage = None;
    chat.state = Some(State::Starting);
    ctx.request_repaint();
}

/// Whether `key` looks like a Claude API key, so a password or a web address pasted by mistake is
/// not kept or sent.
fn key_looks_right(key: &str) -> bool {
    key.starts_with("sk-ant-") && (20..=400).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Ask for the key in the host's own window, keep it and start Claude. The text never passes
/// through the app's fields.
pub(super) fn set_key(app: &mut SolveApp, ctx: &egui::Context) {
    let Some(typed) = app.services.ask_secret.as_ref().and_then(|ask| ask(tr!("ui.web_ai_key_question"))) else { return };
    let key = typed.trim();
    if key.is_empty() {
        return;
    }
    if !key_looks_right(key) {
        app.agent_chat.notice(tr!("ui.web_ai_key_wrong").to_string(), true);
        return;
    }
    if let Some(Err(e)) = app.services.secrets.as_ref().map(|s| s.set(AGENT, key)) {
        app.agent_chat.notice(tr!("ui.ai_keychain_error", error = &e), true);
        return;
    }
    know_key(ctx, true);
    connect(app, ctx);
}

/// Delete the kept key and stop Claude.
pub(super) fn forget_key(app: &mut SolveApp, ctx: &egui::Context) {
    super::disconnect(app);
    if let Some(Err(e)) = app.services.secrets.as_ref().map(|s| s.delete(AGENT)) {
        app.agent_chat.notice(tr!("ui.ai_keychain_error", error = &e), true);
        return;
    }
    know_key(ctx, false);
}

fn know_key(ctx: &egui::Context, saved: bool) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("sc_web_ai_key"), saved));
}

/// A key is kept. The store is read once, not every frame.
pub(super) fn has_key(app: &SolveApp, ctx: &egui::Context) -> bool {
    if let Some(known) = ctx.data(|d| d.get_temp::<bool>(egui::Id::unique("sc_web_ai_key"))) {
        return known;
    }
    if app.services.agent_fetch.is_none() {
        return false;
    }
    let saved = app.services.secrets.as_ref().is_some_and(|s| matches!(s.get(AGENT), Ok(Some(k)) if !k.is_empty()));
    know_key(ctx, saved);
    saved
}
