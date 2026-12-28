//! The names and explanations Claude's own pickers come with (model, effort, mode), which it sends
//! in English only, in the person's language. A text not known here is shown as it was sent.

use std::borrow::Cow;

/// `text`, sent by the agent, as it is shown. Only for showing: values keep the agent's ids.
pub(super) fn in_language(text: &str) -> &str {
    match text {
        "Model" => tr!("ai.claude.model"),
        "AI model to use" => tr!("ai.claude.model_tip"),
        "Default" => tr!("ai.claude.default"),
        "Default (recommended)" => tr!("ai.claude.default_recommended"),
        "Most capable for ambitious work" => tr!("ai.claude.best_ambitious"),
        "For complex work and everyday tasks" => tr!("ai.claude.complex_everyday"),
        "Most efficient for everyday tasks" => tr!("ai.claude.efficient"),
        "Fastest for quick answers" => tr!("ai.claude.fastest"),
        "Effort" => tr!("ai.claude.effort"),
        "Available effort levels for this model" => tr!("ai.claude.effort_tip"),
        "Low" => tr!("ai.claude.low"),
        "Medium" => tr!("ai.claude.medium"),
        "High" => tr!("ai.claude.high"),
        "Xhigh" => tr!("ai.claude.xhigh"),
        "Max" => tr!("ai.claude.max"),
        "Fast mode" => tr!("ai.claude.fast"),
        "Faster responses on supported models" => tr!("ai.claude.fast_tip"),
        "Dynamic workflows on every task, at any effort level" => tr!("ai.claude.ultracode_tip"),
        "On" => tr!("ai.claude.on"),
        "Off" => tr!("ai.claude.off"),
        "Mode" => tr!("ai.claude.mode"),
        "Session permission mode" => tr!("ai.claude.mode_tip"),
        "Manual" => tr!("ai.claude.manual"),
        "Always ask before making changes" => tr!("ai.claude.manual_tip"),
        "Accept edits" => tr!("ai.claude.accept"),
        "Automatically accept all file edits" => tr!("ai.claude.accept_tip"),
        "Plan" => tr!("ai.claude.plan"),
        "Create a plan before making changes" => tr!("ai.claude.plan_tip"),
        "Auto" => tr!("ai.claude.auto"),
        "Claude handles permission decisions" => tr!("ai.claude.auto_tip"),
        "Bypass permissions" => tr!("ai.claude.bypass"),
        "Accepts all permissions" => tr!("ai.claude.bypass_tip"),
        "Agent" => tr!("ai.claude.agent"),
        "Main-thread agent persona" => tr!("ai.claude.agent_tip"),
        "Standard Claude Code agent" => tr!("ai.claude.agent_default_tip"),
        _ => text,
    }
}

/// An explanation, which may be several parts, as in "Haiku · Fastest for quick answers".
pub(super) fn explained(text: &str) -> Cow<'_, str> {
    if text.contains(PART) { text.split(PART).map(in_language).collect::<Vec<_>>().join(PART).into() } else { in_language(text).into() }
}

const PART: &str = " · ";
