//! Definitions of tools that belong to the engine rather than the file system.
use crate::*;

fn spec(name: &str, description: &str, props: Value, required: &[&str]) -> ToolSpec {
    ToolSpec {
        name: name.into(),
        description: description.into(),
        schema: json!({"type":"object","properties":props,"required":required,"additionalProperties":false}),
    }
}

pub(crate) fn specs(s: &Session, cfg: &Config, sub: bool) -> Vec<ToolSpec> {
    let str_ = json!({"type":"string"});
    let list = json!({"type":"array","items":{"type":"string"}});
    let mut v = vec![spec(
        "use_skill",
        "Load the full instructions of a skill listed in the system prompt.",
        json!({"name":str_}),
        &["name"],
    )];
    if s.mode == Mode::Code {
        v.push(spec(
            "find_symbol",
            "Find where a function, type or class is defined, from the repository index.",
            json!({"name":str_,"kind":str_}),
            &["name"],
        ));
    }
    if s.project_id.is_some() {
        v.push(spec(
            "search_project_files",
            "Search reference files the user uploaded to this project.",
            json!({"query":str_}),
            &["query"],
        ));
    }
    if sub {
        return v;
    }
    v.push(spec(
        "ask_user",
        "Ask the user one question, with 2 to 4 options. They may also answer freely.",
        json!({"question":str_,"options":{"type":"array","items":str_,"minItems":2,"maxItems":4}}),
        &["question", "options"],
    ));
    v.push(spec("update_plan", "Show the user a live checklist of the work.", json!({"items":{"type":"array","items":{"type":"object","properties":{"text":str_,"done":{"type":"boolean"}},"required":["text","done"],"additionalProperties":false}}}), &["items"]));
    v.push(spec(
        "create_artifact",
        "Save a previewable document (html, svg, markdown, mermaid or code). Reuse a name to add a version.",
        json!({"name":str_,"kind":{"enum":["html","svg","markdown","mermaid","code"]},"content":str_}),
        &["name", "kind", "content"],
    ));
    if s.mode == Mode::Code {
        v.push(spec(
            "propose_plan",
            "Show a plan and wait for approval. Needed before changing more than one file.",
            json!({"goal":str_,"steps":list,"files":list,"risks":list,"verification":str_}),
            &["goal", "steps", "files", "verification"],
        ));
        v.push(spec("spawn_subagent", "Give a narrow task to a helper with a fresh context; you get back a short result. `explore` and `review` can only read.", json!({"kind":{"enum":["explore","review","worker"]},"task":str_}), &["kind", "task"]));
    }
    if cfg.memory.enabled && !s.incognito {
        v.push(spec("memory_search", "Search saved facts.", json!({"query":str_}), &["query"]));
        v.push(spec("memory_save", "Save one durable fact. A newer fact on the same subject replaces the older one.", json!({"subject":str_,"fact":str_,"quote":{"type":"string","description":"The user's exact words that state this."},"scope":{"enum":["global","project","session"]}}), &["subject", "fact"]));
        v.push(spec("memory_forget", "Delete a saved fact when the user asks for it.", json!({"id":str_}), &["id"]));
        v.push(spec(
            "record_decision",
            "Record an option the user chose or rejected, with the reason.",
            json!({"topic":str_,"choice":str_,"status":{"enum":["chosen","rejected"]},"reason":str_}),
            &["topic", "choice", "status", "reason"],
        ));
    }
    v
}

pub(crate) fn find_tools() -> ToolSpec {
    spec(
        "find_tools",
        "Search the user's connected MCP tools. Matching tools become callable.",
        json!({"query":{"type":"string"}}),
        &["query"],
    )
}
