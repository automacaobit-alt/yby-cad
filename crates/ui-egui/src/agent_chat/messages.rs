//! What the chat's own model requests are made of: messages, tools and tool results in the shape
//! the Anthropic Messages API takes, and what comes back read into text and tool calls. Plain data,
//! without a process, a thread or a clock, so the desktop's endpoint client (`api_client.rs`) and
//! the browser's client (`web_client.rs`) share it.

use serde_json::{Map, Value, json};

use super::agents::Protocol;
use super::backend::{PromptPart, Usage};

/// Longest tool result handed back to the model.
pub(super) const MAX_TOOL_TEXT: usize = 20_000;

/// Most images kept from a single MCP tool result (e.g. `screenshot` or `compare_picture`).
pub(super) const MAX_TOOL_IMAGES: usize = 4;

/// Largest base64 payload kept for one tool-result image (5 MB, matching `attach::MAX_SENT_BYTES`).
pub(super) const MAX_TOOL_IMAGE_BASE64: usize = 5_000_000;

/// Pictures, and PDFs, kept from earlier messages in the conversation (the newest message keeps
/// all of its own). The whole history goes with every request (up to `MAX_REQUESTS_PER_TURN` per
/// message), so older ones are swapped for a short note: otherwise each attached view or file
/// makes every later request bigger, until the endpoint refuses it.
pub(super) const MAX_HISTORY_IMAGES: usize = 2;

/// What an older view becomes in the history.
pub(super) const DROPPED_VIEW_NOTE: &str = "[an earlier picture of the view, removed to keep the request small]";

/// What an older PDF becomes in the history.
pub(super) const DROPPED_DOCUMENT_NOTE: &str = "[an earlier PDF, removed to keep the request small]";

pub(super) const DROPPED_THINKING_NOTE: &str = "[earlier reasoning, removed with older history]";

/// Fallback string when an MCP tool returns only image(s) with no text block.
pub(super) const TOOL_IMAGE_FALLBACK_TEXT: &str = "[a picture of the view]";

/// The API version sent to Anthropic-compatible endpoints. It is the version every such endpoint
/// knows: DeepSeek ignores it, Qwen does not require it, and the Claude API still accepts it.
pub(super) const ANTHROPIC_VERSION: &str = "2023-06-01";

/// Tools the Assistant gate refuses, so the model must not be offered them.
pub(super) const HIDDEN_TOOLS: &[&str] = &[
    "agent_cursor",
    "assistant_list",
    "assistant_read",
    "assistant_reset",
    "assistant_send",
    "assistant_stop",
    "assistant_wait",
    "crash_reports",
    "documents",
    "preferences",
    "quit_app",
];

/// Normalize a tool's top-level JSON schema so strict OpenAI-compatible,
/// Anthropic/Messages, and Responses endpoints always see an object schema
/// with a `"properties"` object (for example, when a parameterless plugin or
/// app tool has `{"type": "object"}` without `"properties"`).
pub(super) fn normalize_tool_schema(schema: Option<&Value>) -> Value {
    let Some(mut obj) = schema.and_then(Value::as_object).cloned() else {
        return json!({"type": "object", "properties": {}});
    };
    if obj.get("type").is_none() {
        obj.insert("type".to_string(), Value::String("object".to_string()));
    }
    if obj.get("type").and_then(Value::as_str) == Some("object") && !obj.get("properties").is_some_and(Value::is_object) {
        obj.insert("properties".to_string(), Value::Object(Map::new()));
    }
    Value::Object(obj)
}

/// An endpoint's refusal as people read it.
pub(super) fn http_error(status: u16, body: &Value) -> String {
    let detail =
        body.pointer("/error/message").or_else(|| body.get("error")).and_then(Value::as_str).unwrap_or("").chars().take(300).collect::<String>();
    let what = match status {
        401 | 403 => tr!("ui.ai_http_key"),
        404 => tr!("ui.ai_http_not_found"),
        429 => tr!("ui.ai_http_busy"),
        413 => tr!("ui.ai_http_too_large"),
        _ => "",
    };
    format!(
        "HTTP {status}{}{}",
        if what.is_empty() { String::new() } else { format!(": {what}") },
        if detail.is_empty() { String::new() } else { format!(" ({detail})") }
    )
}

/// A PDF as an Anthropic `document` block.
pub(super) fn anthropic_document(name: &str, mime: &str, data: &str) -> Value {
    json!({"type": "document", "source": {"type": "base64", "media_type": mime, "data": data}, "title": name})
}

/// The message for what the user typed (and the view, pictures and PDFs, as the endpoint's own
/// content blocks).
pub(super) fn user_message(protocol: Protocol, parts: &[PromptPart]) -> Value {
    let attached = parts.iter().any(|p| matches!(p, PromptPart::Image { .. } | PromptPart::Document { .. }));
    if !attached {
        let text: Vec<&str> = parts.iter().filter_map(|p| if let PromptPart::Text(t) = p { Some(t.as_str()) } else { None }).collect();
        return json!({"role": "user", "content": text.join("\n")});
    }
    let content: Vec<Value> = parts
        .iter()
        .map(|p| match (protocol, p) {
            (_, PromptPart::Text(t)) => json!({"type": "text", "text": t}),
            (Protocol::OpenAi, PromptPart::Image { mime, base64 }) => {
                json!({"type": "image_url", "image_url": {"url": format!("data:{mime};base64,{base64}")}})
            }
            (Protocol::Anthropic, PromptPart::Image { mime, base64 }) => {
                json!({"type": "image", "source": {"type": "base64", "media_type": mime, "data": base64}})
            }
            (Protocol::OpenAi, PromptPart::Document { name, mime, base64, .. }) => {
                json!({"type": "file", "file": {"filename": name, "file_data": format!("data:{mime};base64,{base64}")}})
            }
            (Protocol::Anthropic, PromptPart::Document { name, mime, base64, .. }) => anthropic_document(name, mime, base64),
        })
        .collect();
    json!({"role": "user", "content": content})
}

/// Whether a history message starts a turn: a user message that is not only tool results.
pub(super) fn starts_a_turn(message: &Value) -> bool {
    message["role"] == "user" && !message["content"].as_array().is_some_and(|blocks| blocks.iter().any(|b| b["type"] == "tool_result"))
}

/// Whether a request's error (from [`http_error`]) says the conversation is too long for the
/// model: a request too large (413), or a 400 that names the context window, a prompt too long,
/// or `max_tokens` needing to be at least 1.
pub(super) fn context_full(error: &str) -> bool {
    if error.starts_with("HTTP 413") {
        return true;
    }
    let e = error.to_lowercase();
    e.starts_with("http 400")
        && [
            "context window",
            "context length",
            "context limit",
            "context_length",
            "maximum context",
            "prompt is too long",
            "too many tokens",
            "input is too long",
            "max_tokens must be at least 1",
            "max_completion_tokens must be at least 1",
        ]
        .iter()
        .any(|p| e.contains(p))
}

/// Removes the oldest turn (its message, replies and tool results) when a later turn is left, so
/// the history still starts at a user message. Returns how many messages went (0: one turn only).
pub(super) fn drop_oldest_turn(history: &mut Vec<Value>) -> usize {
    let Some(next) = history.iter().enumerate().skip(1).find(|(_, m)| starts_a_turn(m)).map(|(i, _)| i) else { return 0 };
    history.drain(..next);
    next
}

/// One tool call the endpoint asked for.
#[derive(Debug)]
pub(super) struct Call {
    pub(super) id: String,
    pub(super) name: String,
    /// The arguments as an object, or why they cannot be used.
    pub(super) arguments: Result<Value, String>,
}

/// An answer from the endpoint, in the protocol's shape.
#[derive(Debug)]
pub(super) struct Reply {
    /// Text to show: `(thought, text)` in the order it came.
    pub(super) text: Vec<(bool, String)>,
    pub(super) calls: Vec<Call>,
    /// The assistant message to keep in the history, in the endpoint's own shape. Tool calls are
    /// capped to the ones the loop answers, so every call kept here gets a result.
    pub(super) assistant: Value,
    /// Why the answer stopped, as the turn-end reason the chat knows: empty for a normal end,
    /// `max_tokens` for an answer cut off at its length limit, `refusal` when the model declined.
    pub(super) stop: &'static str,
    /// Whether text/thought chunks were already emitted live during SSE streaming.
    pub(super) streamed: bool,
    /// Token / context-window usage reported with this answer, if any.
    pub(super) usage: Option<Usage>,
}

pub(super) fn parse_usage_obj(u: &Value) -> Option<Usage> {
    let base_input = u.get("input_tokens").or_else(|| u.get("prompt_tokens")).or_else(|| u.get("promptTokenCount")).and_then(Value::as_u64);
    let cache_create = u.get("cache_creation_input_tokens").and_then(Value::as_u64).unwrap_or(0);
    let cache_read = u.get("cache_read_input_tokens").and_then(Value::as_u64).unwrap_or(0);
    let input_tokens = match base_input {
        Some(n) => Some(n.saturating_add(cache_create).saturating_add(cache_read)),
        None if cache_create > 0 || cache_read > 0 => Some(cache_create.saturating_add(cache_read)),
        None => None,
    };
    let output_tokens =
        u.get("output_tokens").or_else(|| u.get("completion_tokens")).or_else(|| u.get("candidatesTokenCount")).and_then(Value::as_u64);
    let context_window = u.get("context_window").or_else(|| u.get("contextWindow")).or_else(|| u.get("max_tokens")).and_then(Value::as_u64);
    let usage = Usage { input_tokens, output_tokens, context_window, compact_window: None };
    (!usage.is_empty()).then_some(usage)
}

pub(super) fn body_usage(body: &Value) -> Option<Usage> {
    body.get("usage").or_else(|| body.get("usageMetadata")).and_then(parse_usage_obj)
}

/// The turn-end reason for an Anthropic `stop_reason` or an OpenAI `finish_reason`. Anything
/// else, including a value a server made up, is a normal end.
pub(super) fn stop_reason(reason: Option<&str>) -> &'static str {
    match reason {
        Some("max_tokens" | "length") => "max_tokens",
        Some("refusal" | "content_filter") => "refusal",
        _ => "",
    }
}

pub(super) fn anthropic_reply(body: &Value) -> Reply {
    let content = body.get("content").cloned().unwrap_or(Value::Null);
    let stop = stop_reason(body.get("stop_reason").and_then(Value::as_str));
    let mut text = Vec::new();
    let mut calls = Vec::new();
    let assistant = match &content {
        Value::Array(blocks) => {
            // Keep the answer as it came (thinking blocks and signatures included), but leave out
            // tool calls beyond the loop's cap so every `tool_use` kept gets its `tool_result`.
            let mut kept = Vec::new();
            for (i, block) in blocks.iter().take(128).enumerate() {
                match block.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        if let Some(t) = block.get("text").and_then(Value::as_str).filter(|t| !t.trim().is_empty()) {
                            text.push((false, t.to_string()));
                        }
                        kept.push(block.clone());
                    }
                    Some("thinking") => {
                        let thought = block.get("thinking").or_else(|| block.get("text"));
                        if let Some(t) = thought.and_then(Value::as_str).filter(|t| !t.trim().is_empty()) {
                            text.push((true, t.to_string()));
                        }
                        kept.push(block.clone());
                    }
                    // A call cut off at the length limit has incomplete input: not run, not kept.
                    Some("tool_use") if stop == "max_tokens" => {}
                    Some("tool_use") if calls.len() < 32 => {
                        calls.push(Call {
                            id: block.get("id").and_then(Value::as_str).map_or_else(|| format!("toolu-{i}"), str::to_string),
                            name: block.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
                            arguments: match block.get("input") {
                                None | Some(Value::Null) => Ok(json!({})),
                                Some(v @ Value::Object(_)) => Ok(v.clone()),
                                Some(_) => Err("the tool arguments must be a JSON object".into()),
                            },
                        });
                        kept.push(block.clone());
                    }
                    Some("tool_use") => {}
                    _ => kept.push(block.clone()),
                }
            }
            json!({"role": "assistant", "content": kept})
        }
        // An endpoint that answers with plain text instead of content blocks.
        Value::String(s) => {
            if !s.trim().is_empty() {
                text.push((false, s.clone()));
            }
            json!({"role": "assistant", "content": content.clone()})
        }
        _ => json!({"role": "assistant", "content": content.clone()}),
    };
    Reply { text, calls, assistant, stop, streamed: false, usage: body_usage(body) }
}

/// Keeps every picture and PDF the newest message carries (the one being sent, which may carry
/// several) and the newest `keep` pictures and `keep` PDFs in the rest of the history (pictures the
/// user attached and the tool results' screenshots and overlays alike), and swaps every older one
/// for a short note, so the model still knows it was shown. Text is never touched. Pictures come as
/// OpenAI `image_url` parts (in user `content` or tool `tool_images`) or Anthropic `image` blocks
/// (in user `content` or `tool_result.content`), PDFs as `file` parts or `document` blocks,
/// depending on the endpoint. True when one was swapped.
pub(super) fn drop_old_views(history: &mut [Value], keep: usize) -> bool {
    let newest = history.iter().rposition(starts_a_turn);
    let (mut pictures, mut documents) = (0, 0);
    let mut dropped = false;
    let mut visit = |part: &mut Value| {
        let (seen, note) = match part.get("type").and_then(Value::as_str) {
            Some("image_url" | "image") => (&mut pictures, DROPPED_VIEW_NOTE),
            Some("file" | "document") => (&mut documents, DROPPED_DOCUMENT_NOTE),
            _ => return,
        };
        *seen += 1;
        if *seen > keep {
            *part = json!({"type": "text", "text": note});
            dropped = true;
        }
    };
    for (i, msg) in history.iter_mut().enumerate().rev() {
        if let Some(tool_images) = msg.get_mut("tool_images").and_then(Value::as_array_mut) {
            for part in tool_images.iter_mut().rev() {
                if part.get("type").and_then(Value::as_str) == Some("image_url") {
                    visit(part);
                }
            }
        }
        // The message being sent keeps all of its own.
        if Some(i) == newest {
            continue;
        }
        let Some(content) = msg.get_mut("content").and_then(Value::as_array_mut) else { continue };
        for part in content.iter_mut().rev() {
            if part.get("type").and_then(Value::as_str) == Some("tool_result") {
                if let Some(nested) = part.get_mut("content").and_then(Value::as_array_mut) {
                    for sub in nested.iter_mut().rev() {
                        if sub.get("type").and_then(Value::as_str) == Some("image") {
                            visit(sub);
                        }
                    }
                }
            } else {
                visit(part);
            }
        }
    }
    dropped
}

/// The bytes of the pictures and PDFs in these messages, as sent (their text, base64 included).
pub(super) fn media_bytes(history: &[Value]) -> usize {
    fn text(v: &Value) -> usize {
        match v {
            Value::String(s) => s.len(),
            Value::Array(a) => a.iter().map(text).sum(),
            Value::Object(o) => o.values().map(text).sum(),
            _ => 0,
        }
    }
    history
        .iter()
        .filter_map(|m| m.get("content").and_then(Value::as_array))
        .flatten()
        .filter(|p| matches!(p.get("type").and_then(Value::as_str), Some("image_url" | "image" | "file" | "document")))
        .map(text)
        .sum()
}

/// Takes Anthropic thinking blocks out of every earlier reply. Each one is signed against all
/// the conversation before it, so once a dropped view or trimmed message changes that, the API
/// refuses the whole request (#9417); leaving earlier thinking out is allowed. A reply that was
/// only thinking keeps a note, as the API takes no assistant message without content.
/// [`drop_thinking`] for the finished turns only: the turn under way keeps its reasoning, which
/// Anthropic needs back unchanged with the tool results it led to.
pub(super) fn drop_finished_thinking(history: &mut [Value]) {
    let current = history.iter().rposition(starts_a_turn).unwrap_or(0);
    if let Some(finished) = history.get_mut(..current) {
        drop_thinking(finished);
    }
}

pub(super) fn drop_thinking(history: &mut [Value]) {
    for msg in history.iter_mut().filter(|m| m["role"] == "assistant") {
        let Some(content) = msg.get_mut("content").and_then(Value::as_array_mut) else { continue };
        let before = content.len();
        content.retain(|b| !matches!(b.get("type").and_then(Value::as_str), Some("thinking" | "redacted_thinking")));
        if content.is_empty() && before > 0 {
            content.push(json!({"type": "text", "text": DROPPED_THINKING_NOTE}));
        }
    }
}

/// MCP `tools/list` as Anthropic tools (the hidden ones left out).
pub(super) fn anthropic_tools(list: &Value) -> Vec<Value> {
    list.get("tools")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .take(128)
                .filter_map(|t| {
                    let name = api_tool_name(t.get("name")?.as_str()?)?;
                    if HIDDEN_TOOLS.contains(&name.as_str()) {
                        return None;
                    }
                    let schema = normalize_tool_schema(t.get("inputSchema"));
                    Some(json!({
                        "name": name,
                        "description": t.get("description").and_then(Value::as_str).unwrap_or(""),
                        "input_schema": schema,
                    }))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The offered tools' names, whichever shape the endpoint takes.
pub(super) fn tool_names(list: &Value) -> Vec<String> {
    list.get("tools")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .take(128)
                .filter_map(|t| {
                    let name = api_tool_name(t.get("name")?.as_str()?)?;
                    (!HIDDEN_TOOLS.contains(&name.as_str())).then_some(name)
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A tool's name as the model APIs take it (letters, digits, `_` and `-`, at most 64): a plugin
/// tool's `<plugin>.<entry>` is offered as `<plugin>__<entry>` (plugin and entry ids never hold
/// `_`). A name that still does not fit is not offered.
pub(super) fn api_tool_name(name: &str) -> Option<String> {
    let api = name.replacen('.', "__", 1);
    (!api.is_empty() && api.len() <= 64 && api.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')).then_some(api)
}

/// `{base}/v1/{path}`, whether the user's base URL ends in `/v1` or in the endpoint root the
/// provider's documentation gives (Anthropic's `https://api.anthropic.com`, DeepSeek's
/// `https://api.deepseek.com/anthropic`).
pub(super) fn endpoint(base_url: &str, path: &str) -> String {
    let base = base_url.trim_end_matches('/');
    if base.to_ascii_lowercase().ends_with("/v1") { format!("{base}/{path}") } else { format!("{base}/v1/{path}") }
}

/// A validated image returned by an MCP tool (such as `screenshot` or `compare_picture`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ToolImage {
    pub(super) mime_type: String,
    pub(super) data_base64: String,
}

impl ToolImage {
    pub(super) fn data_url(&self) -> String {
        format!("data:{};base64,{}", self.mime_type, self.data_base64)
    }

    pub(super) fn openai_part(&self) -> Value {
        json!({"type": "image_url", "image_url": {"url": self.data_url()}})
    }

    pub(super) fn anthropic_block(&self) -> Value {
        json!({"type": "image", "source": {"type": "base64", "media_type": self.mime_type, "data": self.data_base64}})
    }
}

/// Structured result of one MCP `tools/call`: bounded text, validated images, and error flag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ToolOutput {
    pub(super) text: String,
    pub(super) images: Vec<ToolImage>,
    pub(super) failed: bool,
}

impl ToolOutput {
    pub(super) fn plain(text: String, failed: bool) -> Self {
        Self { text, images: Vec::new(), failed }
    }

    pub(super) fn display_text(&self) -> String {
        if self.text.is_empty() && !self.images.is_empty() { TOOL_IMAGE_FALLBACK_TEXT.to_string() } else { self.text.chars().take(2000).collect() }
    }
}

pub(super) fn base64_digit(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Whether `data` is canonical non-empty standard base64 (RFC 4648) with at most two trailing `=`.
pub(super) fn is_valid_base64(data: &str) -> bool {
    let bytes = data.as_bytes();
    if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
        return false;
    }
    let padding = if bytes.ends_with(b"==") {
        2
    } else if bytes.ends_with(b"=") {
        1
    } else {
        0
    };
    let payload_len = bytes.len() - padding;
    if payload_len == 0 || !bytes[..payload_len].iter().all(|&b| base64_digit(b).is_some()) {
        return false;
    }
    if padding > 0 {
        let Some(last) = base64_digit(bytes[payload_len - 1]) else { return false };
        let mask = if padding == 2 { 0x0f } else { 0x03 };
        if last & mask != 0 {
            return false;
        }
    }
    true
}

/// Decodes up to `max_bytes` leading bytes of a validated standard base64 string.
pub(super) fn decode_base64_prefix(data: &str, max_bytes: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(max_bytes);
    for chunk in data.as_bytes().as_chunks::<4>().0 {
        if out.len() >= max_bytes {
            break;
        }
        let Some(d0) = base64_digit(chunk[0]) else { break };
        let Some(d1) = base64_digit(chunk[1]) else { break };
        let pad = if chunk[2] == b'=' {
            2
        } else if chunk[3] == b'=' {
            1
        } else {
            0
        };
        let d2 = if pad < 2 { base64_digit(chunk[2]).unwrap_or(0) } else { 0 };
        let d3 = if pad == 0 { base64_digit(chunk[3]).unwrap_or(0) } else { 0 };
        let n = (u32::from(d0) << 18) | (u32::from(d1) << 12) | (u32::from(d2) << 6) | u32::from(d3);
        let take = (3 - pad).min(max_bytes - out.len());
        for i in 0..take {
            out.push(((n >> (16 - i * 8)) & 0xff) as u8);
        }
    }
    out
}

pub(super) fn matches_image_header(mime_type: &str, header: &[u8]) -> bool {
    match mime_type {
        "image/png" => header.starts_with(b"\x89PNG\r\n\x1a\n"),
        "image/jpeg" => header.starts_with(&[0xff, 0xd8, 0xff]),
        "image/gif" => header.starts_with(b"GIF87a") || header.starts_with(b"GIF89a"),
        "image/webp" => header.starts_with(b"RIFF") && header.get(8..12) == Some(b"WEBP".as_slice()),
        _ => false,
    }
}

/// Validates an MCP image content block (supported MIME type, size limit, canonical base64, and
/// image magic header).
pub(super) fn validated_tool_image(mime: &str, data: &str) -> Option<ToolImage> {
    let mime_type = match mime.trim().to_ascii_lowercase().as_str() {
        "image/png" => "image/png",
        "image/jpeg" | "image/jpg" => "image/jpeg",
        "image/gif" => "image/gif",
        "image/webp" => "image/webp",
        _ => return None,
    };
    let data = data.trim();
    if data.is_empty() || data.len() > MAX_TOOL_IMAGE_BASE64 || !is_valid_base64(data) {
        return None;
    }
    let header = decode_base64_prefix(data, 12);
    if !matches_image_header(mime_type, &header) {
        return None;
    }
    Some(ToolImage { mime_type: mime_type.to_string(), data_base64: data.to_string() })
}

/// One Anthropic `tool_result` block. Plain-text results use string `content`; results with images
/// use Anthropic's native content block array (`text` + `image`).
pub(super) fn anthropic_tool_result(tool_use_id: &str, output: &ToolOutput) -> Value {
    let content = if output.images.is_empty() {
        Value::String(output.text.clone())
    } else {
        let mut blocks = Vec::with_capacity(output.images.len() + usize::from(!output.text.is_empty()));
        if !output.text.is_empty() {
            blocks.push(json!({"type": "text", "text": output.text}));
        }
        blocks.extend(output.images.iter().map(ToolImage::anthropic_block));
        Value::Array(blocks)
    };
    json!({"type": "tool_result", "tool_use_id": tool_use_id, "content": content, "is_error": output.failed})
}

/// A tool call's result as bounded text and validated images for the model, plus whether it failed.
pub(super) fn extract_tool_output(r: &Value) -> ToolOutput {
    let failed = r.get("isError").and_then(Value::as_bool).unwrap_or(false);
    let mut text_parts: Vec<String> = Vec::new();
    let mut images: Vec<ToolImage> = Vec::new();
    if let Some(items) = r.get("content").and_then(Value::as_array) {
        for c in items.iter().take(16) {
            match c.get("type").and_then(Value::as_str) {
                Some("text") => {
                    if let Some(t) = c.get("text").and_then(Value::as_str) {
                        text_parts.push(t.to_string());
                    }
                }
                Some("image") => {
                    let mime = c.get("mimeType").and_then(Value::as_str).unwrap_or("");
                    let data = c.get("data").and_then(Value::as_str).unwrap_or("");
                    if images.len() < MAX_TOOL_IMAGES
                        && let Some(img) = validated_tool_image(mime, data)
                    {
                        images.push(img);
                    } else {
                        text_parts.push(TOOL_IMAGE_FALLBACK_TEXT.to_string());
                    }
                }
                _ => {}
            }
        }
    }
    let mut text = text_parts.join("\n");
    if text.len() > MAX_TOOL_TEXT {
        let mut cut = MAX_TOOL_TEXT;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push_str("\n…(cut)");
    }
    ToolOutput { text, images, failed }
}

/// What a tool call card says: the tool and, for `execute` and `batch`, the commands.
pub(super) fn tool_title(name: &str, args: &Value) -> String {
    match name {
        "execute" => format!("execute: {}", args.get("command").and_then(Value::as_str).unwrap_or("?")),
        "batch" => {
            let ids: Vec<&str> = args
                .get("commands")
                .and_then(Value::as_array)
                .map(|c| c.iter().filter_map(|s| s.get("command").and_then(Value::as_str)).take(4).collect())
                .unwrap_or_default();
            format!("batch: {}", ids.join(", "))
        }
        _ => name.to_string(),
    }
}
