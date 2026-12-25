//! A language model MBL runs itself, on the server's NPU.
//!
//! Such a model reads a short context (about 2 000 tokens), so a request is cut to fit: the
//! instructions, the tools in a compact form, and the newest messages. Tools are described and
//! called in the text the way the Qwen models were trained to
//! (`<tool_call>{"name": …, "arguments": …}</tool_call>`), which works with every HailoRT version.
//! The small ones often leave the marks out, so a bare JSON object is read as a call too.

use std::sync::Arc;

use mbl_core::{Error, Result};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::{
    ChatRequest, ChatResponse, Message, Role, StopReason, TextSink, ToolCall, ToolSpec, Usage,
};

/// Runs language models on this computer.
pub trait LocalModel: Send + Sync + std::fmt::Debug {
    /// Names of the installed models.
    fn models(&self) -> Vec<String>;

    /// Answer `messages` (each a JSON object with `role` and `content`). Blocks until done.
    /// `on_text` gets each new piece and returns false to stop.
    fn generate(
        &self,
        model: &str,
        messages: &[String],
        max_tokens: u32,
        on_text: &mut dyn FnMut(&str) -> bool,
    ) -> Result<()>;
}

/// Longest answer.
const MAX_ANSWER_TOKENS: u32 = 500;
/// Longest prompt, in characters: what is left of the context at about three to a token.
const MAX_PROMPT_CHARS: usize = 4_500;
/// Longest single message from the conversation or a tool.
const MAX_MESSAGE_CHARS: usize = 1_500;

const THINK: (&str, &str) = ("<think>", "</think>");
const CALL: (&str, &str) = ("<tool_call>", "</tool_call>");
const END_MARKS: &[&str] = &["<|im_end|>", "<|endoftext|>"];

fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// A tool as short as it can be: the first sentence and each argument's name and type.
fn compact(tool: &ToolSpec) -> Value {
    let first = tool.description.split_inclusive(". ").next().unwrap_or_default().trim();
    let mut properties = serde_json::Map::new();
    for (name, schema) in tool.parameters["properties"].as_object().into_iter().flatten() {
        let mut short = json!({ "type": schema.get("type").cloned().unwrap_or(json!("string")) });
        if let Some(values) = schema.get("enum") {
            short["enum"] = values.clone();
        }
        properties.insert(name.clone(), short);
    }
    json!({
        "type": "function",
        "function": {
            "name": tool.name,
            "description": cut(first, 160),
            "parameters": {
                "type": "object",
                "properties": properties,
                "required": tool.parameters.get("required").cloned().unwrap_or(json!([])),
            },
        },
    })
}

fn tool_rules(tools: &[ToolSpec]) -> String {
    let list: Vec<String> = tools.iter().map(|t| compact(t).to_string()).collect();
    format!(
        "\n\n# Tools\n\nYou may call one or more functions to assist with the user query.\n\n\
         You are provided with function signatures within <tools></tools> XML tags:\n<tools>\n{}\n\
         </tools>\n\nFor each function call, return a json object with function name and arguments \
         within <tool_call></tool_call> XML tags:\n<tool_call>\n{{\"name\": <function-name>, \
         \"arguments\": <args-json-object>}}\n</tool_call>",
        list.join("\n")
    )
}

/// The request as role and text, cut to the model's context: the instructions stay, then as many
/// of the newest messages as fit (always the last one).
fn prompt(model: &str, request: &ChatRequest) -> Vec<String> {
    let mut system: String = request
        .messages
        .iter()
        .filter(|m| m.role == Role::System)
        .map(|m| m.content.as_str())
        .collect::<Vec<_>>()
        .join("\n\n");
    if !request.tools.is_empty() {
        system.push_str(&tool_rules(&request.tools));
    }
    // Qwen3 thinks at length before it answers unless told not to.
    if model.starts_with("Qwen3") {
        system.push_str("\n\n/no_think");
    }

    let mut turns: Vec<(&str, String)> = Vec::new();
    for m in &request.messages {
        match m.role {
            Role::System => {}
            Role::User => turns.push(("user", cut(&m.content, MAX_MESSAGE_CHARS))),
            Role::Assistant => turns.push(("assistant", assistant_turn(m))),
            Role::Tool => {
                let text = format!(
                    "<tool_response>\n{}\n</tool_response>",
                    cut(&m.content, MAX_MESSAGE_CHARS)
                );
                match turns.last_mut() {
                    Some((role, last))
                        if *role == "user" && last.starts_with("<tool_response>") =>
                    {
                        last.push('\n');
                        last.push_str(&text);
                    }
                    _ => turns.push(("user", text)),
                }
            }
        }
    }
    let mut room = MAX_PROMPT_CHARS.saturating_sub(system.chars().count());
    let mut kept: Vec<(&str, String)> = Vec::new();
    for (role, text) in turns.into_iter().rev() {
        let size = text.chars().count();
        if size > room && !kept.is_empty() {
            break;
        }
        room = room.saturating_sub(size);
        kept.push((role, text));
    }
    kept.push(("system", system));
    kept.reverse();
    // A conversation starts with the person, not with half an exchange.
    while kept.len() > 2 && kept[1].0 == "assistant" {
        kept.remove(1);
    }
    kept.into_iter()
        .map(|(role, text)| json!({ "role": role, "content": text }).to_string())
        .collect()
}

fn assistant_turn(m: &Message) -> String {
    let mut text = cut(&m.content, MAX_MESSAGE_CHARS);
    for call in &m.tool_calls {
        if !text.is_empty() {
            text.push('\n');
        }
        let call = json!({ "name": call.name, "arguments": call.arguments });
        text.push_str(&format!("{}\n{call}\n{}", CALL.0, CALL.1));
    }
    text
}

/// The part of `raw` meant for the person. While more may come, the end is held back when it
/// could be the start of a mark.
fn visible(raw: &str, done: bool) -> String {
    let mut out = String::new();
    let mut rest = raw;
    loop {
        let next = [THINK.0, CALL.0]
            .into_iter()
            .chain(END_MARKS.iter().copied())
            .filter_map(|mark| rest.find(mark).map(|at| (at, mark)))
            .min();
        let Some((at, mark)) = next else { break };
        out.push_str(&rest[..at]);
        rest = &rest[at + mark.len()..];
        let close = match mark {
            m if m == THINK.0 => THINK.1,
            m if m == CALL.0 => CALL.1,
            _ => continue,
        };
        rest = rest.find(close).map_or("", |end| &rest[end + close.len()..]);
    }
    if !done {
        let held = [THINK.0, CALL.0]
            .iter()
            .chain(END_MARKS)
            .flat_map(|mark| (1..mark.len()).rev().map(move |n| &mark[..n]))
            .filter(|start| rest.ends_with(start))
            .map(str::len)
            .max()
            .unwrap_or(0);
        rest = &rest[..rest.len() - held];
        // A code block may turn out to hold a tool call.
        let end = rest.trim_end();
        let end = end.strip_suffix("json").unwrap_or(end);
        rest = end.strip_suffix("```").unwrap_or(rest);
    }
    out.push_str(rest);
    let out = out.trim_start();
    if done { out.trim_end().to_owned() } else { out.to_owned() }
}

/// Where a JSON object that looks like a tool call may start: `{` and then (the start of) its
/// `"name"`, with the ``` some models put before it.
fn call_start(raw: &str) -> Option<usize> {
    let at = raw.char_indices().filter(|(_, c)| *c == '{').map(|(at, _)| at).find(|at| {
        let rest = raw[at + 1..].trim_start();
        rest.starts_with("\"name\"") || "\"name\"".starts_with(rest)
    })?;
    let before = raw[..at].trim_end();
    let before = before.strip_suffix("json").unwrap_or(before);
    Some(before.strip_suffix("```").map_or(at, str::len))
}

/// The part of `raw` before a tool call, or before what could become one.
fn before_call(raw: &str) -> &str {
    call_start(raw).map_or(raw, |at| &raw[..at])
}

/// The JSON object `text` starts with, whatever follows it. Small models sometimes forget the
/// last braces.
fn first_object(text: &str) -> Option<Value> {
    let read = |text: &str| {
        serde_json::Deserializer::from_str(text).into_iter::<Value>().next().and_then(|v| v.ok())
    };
    read(text)
        .or_else(|| read(&format!("{}}}", text.trim_end())))
        .or_else(|| read(&format!("{}}}}}", text.trim_end())))
        .filter(Value::is_object)
}

/// The calls in `raw`, with or without marks around them. A name that was not offered counts
/// only together with arguments; the caller then tells the model there is no such tool.
fn tool_calls(raw: &str, tools: &[ToolSpec]) -> Vec<ToolCall> {
    let raw = raw.rsplit_once(THINK.1).map_or(raw, |(_, answer)| answer);
    let mut found: Vec<(String, Value)> = Vec::new();
    for (at, _) in raw.match_indices('{') {
        let Some(call) = first_object(&raw[at..]) else { continue };
        let Some(name) = call["name"].as_str() else { continue };
        let arguments = match &call["arguments"] {
            Value::Object(_) => call["arguments"].clone(),
            Value::String(text) => crate::parse_arguments(text),
            _ if tools.iter().any(|t| t.name == name) => json!({}),
            _ => continue,
        };
        // The small models repeat themselves.
        if !found.iter().any(|(n, a)| n == name && *a == arguments) {
            found.push((name.to_owned(), arguments));
        }
    }
    found
        .into_iter()
        .enumerate()
        .map(|(i, (name, arguments))| ToolCall { id: format!("call_{i}"), name, arguments })
        .collect()
}

/// Where `text` starts to say the same thing over and over: at least three times in a row, 20 to
/// 300 characters each. Gives the end of the first time.
fn repeats_from(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let n = bytes.len();
    let period = (20..=300).take_while(|p| p * 3 <= n).find(|p| {
        let tail = &bytes[n - 3 * p..];
        tail[..2 * p] == tail[*p..] && tail[..*p].iter().any(|b| *b != tail[0])
    })?;
    let mut end = n - 2 * period;
    while !text.is_char_boundary(end) {
        end += 1;
    }
    Some(end)
}

pub async fn chat(
    local: Arc<dyn LocalModel>,
    model: &str,
    request: &ChatRequest,
    mut on_text: Option<TextSink<'_>>,
) -> Result<ChatResponse> {
    let messages = prompt(model, request);
    let max_tokens = request.max_tokens.min(MAX_ANSWER_TOKENS);
    let (sender, mut pieces) = mpsc::unbounded_channel::<String>();
    let name = model.to_owned();
    // The model stops at its next word when this future is dropped. (A chat in the web app is
    // finished and stored also when the person leaves the page.)
    let work = tokio::task::spawn_blocking(move || {
        let mut written = String::new();
        local.generate(&name, &messages, max_tokens, &mut |piece| {
            written.push_str(piece);
            // A small model that starts to repeat itself does not stop on its own.
            sender.send(piece.to_owned()).is_ok() && repeats_from(&written).is_none()
        })
    });
    let with_tools = !request.tools.is_empty();
    let mut raw = String::new();
    let mut shown = 0;
    while let Some(piece) = pieces.recv().await {
        raw.push_str(&piece);
        if let Some(sink) = on_text.as_mut() {
            let text = visible(if with_tools { before_call(&raw) } else { &raw }, false);
            if let Some(new) = text.get(shown..).filter(|new| !new.is_empty()) {
                sink(new);
                shown = text.len();
            }
        }
    }
    work.await.map_err(Error::internal)??;
    if let Some(end) = repeats_from(&raw) {
        raw.truncate(end);
    }
    let tool_calls = if with_tools { tool_calls(&raw, &request.tools) } else { Vec::new() };
    // What a model writes after a call is guesswork: the tool has not answered yet.
    let text = visible(if tool_calls.is_empty() { &raw } else { before_call(&raw) }, true);
    if let Some(sink) = on_text.as_mut()
        && let Some(new) = text.get(shown..).filter(|new| !new.is_empty())
    {
        sink(new);
    }
    let stop = if tool_calls.is_empty() { StopReason::EndTurn } else { StopReason::ToolUse };
    Ok(ChatResponse {
        text,
        tool_calls,
        stop,
        usage: Usage::default(),
        model: Some(model.to_owned()),
        raw: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    struct Scripted(&'static [&'static str]);

    impl LocalModel for Scripted {
        fn models(&self) -> Vec<String> {
            vec!["Scripted".into()]
        }

        fn generate(
            &self,
            _model: &str,
            _messages: &[String],
            _max_tokens: u32,
            on_text: &mut dyn FnMut(&str) -> bool,
        ) -> Result<()> {
            for piece in self.0 {
                if !on_text(piece) {
                    break;
                }
            }
            Ok(())
        }
    }

    fn search() -> ToolSpec {
        ToolSpec {
            name: "search_media".into(),
            description: "Searches the library. Supports many operators that take long to explain."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": { "query": { "type": "string", "description": "long text" } },
                "required": ["query"],
            }),
        }
    }

    fn role(message: &str) -> String {
        let value: Value = serde_json::from_str(message).unwrap();
        value["role"].as_str().unwrap().to_owned()
    }

    #[tokio::test]
    async fn marks_and_thoughts_are_never_shown_even_when_split() {
        let model = Scripted(&["<thi", "nk>hm</think>\n\nHel", "lo <", "3 there<|im", "_end|>"]);
        let mut seen = Vec::new();
        let mut sink = |t: &str| seen.push(t.to_owned());
        let answer =
            chat(Arc::new(model), "m", &ChatRequest::default(), Some(&mut sink)).await.unwrap();
        assert_eq!(answer.text, "Hello <3 there");
        assert_eq!(seen.concat(), "Hello <3 there");
        assert_eq!(answer.stop, StopReason::EndTurn);
    }

    #[tokio::test]
    async fn tool_calls_are_read_from_the_text() {
        let model = Scripted(&[
            "<tool_call>\n{\"name\": \"search_media\", ",
            "\"arguments\": {\"query\": \"heat\"}}\n</tool_call>",
        ]);
        let request = ChatRequest { tools: vec![search()], ..Default::default() };
        let answer = chat(Arc::new(model), "m", &request, None).await.unwrap();
        assert_eq!(answer.stop, StopReason::ToolUse);
        assert_eq!(answer.text, "");
        assert_eq!(answer.tool_calls[0].name, "search_media");
        assert_eq!(answer.tool_calls[0].arguments, json!({ "query": "heat" }));
        assert!(tool_calls("<tool_call>not json</tool_call>", &[search()]).is_empty());
    }

    /// What Qwen2.5 1.5B wrote on a Hailo-10H.
    #[tokio::test]
    async fn calls_without_marks_are_read_and_never_shown() {
        let written: [&'static [&'static str]; 6] = [
            &["{\"na", "me\": \"search_media\", \"arguments\": {\"q\": \"Heat\"}}"],
            &[
                "{\n  \"name\": \"search_media\",\n",
                "  \"arguments\": {\n \"q\": \"Heat\"\n }\n}\n>",
            ],
            &["{", "\"name\": \"search_media\", \"arguments\": {\"q\": \"Heat\"}}}"],
            &["{\"name\": \"search_media\", \"arguments\": {\"q\": \"Heat\"}}\n<tool_call>\n''"],
            &["```json\n", "{\"name\": \"search_media\", \"arguments\": {\"q\": \"Heat\"}}\n```"],
            &["{\"name\": \"search_media\", \"arguments\": {\"q\": \"Heat\"}"],
        ];
        for pieces in written {
            let request = ChatRequest { tools: vec![search()], ..Default::default() };
            let mut seen = String::new();
            let mut sink = |t: &str| seen.push_str(t);
            let answer =
                chat(Arc::new(Scripted(pieces)), "m", &request, Some(&mut sink)).await.unwrap();
            assert_eq!(answer.tool_calls.len(), 1, "{pieces:?}");
            assert_eq!(answer.tool_calls[0].arguments, json!({ "q": "Heat" }), "{pieces:?}");
            assert_eq!((answer.text.as_str(), answer.stop), ("", StopReason::ToolUse));
            assert!(!seen.contains('{') && !seen.contains("name"), "{seen:?}");
        }
    }

    #[tokio::test]
    async fn an_answer_that_repeats_itself_is_stopped() {
        const AGAIN: &str = " De kan vara en del av en serie, en del av en film på två delar.";
        let model = Scripted(&["En film.", AGAIN, AGAIN, AGAIN, AGAIN, "never reached"]);
        let answer = chat(Arc::new(model), "m", &ChatRequest::default(), None).await.unwrap();
        assert_eq!(answer.text, format!("En film.{AGAIN}"));
        assert!(repeats_from(&"-".repeat(200)).is_none());
        assert!(repeats_from("Heat, Ronin and Casino. Heat is the best of them.").is_none());
    }

    #[tokio::test]
    async fn braces_in_an_answer_are_not_a_call() {
        let model = Scripted(&["Write {na", "me} or {\"name\": \"Heat\"}", " there."]);
        let request = ChatRequest { tools: vec![search()], ..Default::default() };
        let mut seen = String::new();
        let mut sink = |t: &str| seen.push_str(t);
        let answer = chat(Arc::new(model), "m", &request, Some(&mut sink)).await.unwrap();
        assert_eq!(answer.text, "Write {name} or {\"name\": \"Heat\"} there.");
        assert_eq!(seen, answer.text);
        assert!(answer.tool_calls.is_empty());
    }

    #[test]
    fn long_conversations_are_cut_to_the_newest() {
        let mut messages = vec![Message::system("Be brief.")];
        for n in 0..40 {
            messages.push(Message::user(format!("question {n} {}", "x".repeat(300))));
            messages.push(Message::assistant(format!("answer {n}")));
        }
        messages.push(Message::user("the last question"));
        let request = ChatRequest { messages, tools: vec![search()], max_tokens: 100 };
        let sent = prompt("Qwen2.5 1.5B", &request);
        assert!(sent.iter().map(|m| m.chars().count()).sum::<usize>() < MAX_PROMPT_CHARS + 800);
        assert_eq!((role(&sent[0]).as_str(), role(&sent[1]).as_str()), ("system", "user"));
        assert!(sent[0].contains("search_media") && !sent[0].contains("operators"));
        assert!(sent.last().unwrap().contains("the last question"));
        assert!(!sent.iter().any(|m| m.contains("question 0 ")));
    }

    #[test]
    fn tool_results_go_back_in_one_turn() {
        let call = ToolCall { id: "a".into(), name: "f".into(), arguments: json!({ "x": 1 }) };
        let request = ChatRequest {
            messages: vec![
                Message::user("hi"),
                Message { tool_calls: vec![call], ..Message::assistant("") },
                Message::tool_result("a", "one"),
                Message::tool_result("b", "two"),
            ],
            ..Default::default()
        };
        let sent = prompt("Qwen3 1.7B", &request);
        let roles: Vec<_> = sent.iter().map(|m| role(m)).collect();
        assert_eq!(roles, ["system", "user", "assistant", "user"]);
        assert!(sent[0].contains("/no_think"));
        assert!(sent[2].contains("<tool_call>"));
        assert!(sent[3].contains("one") && sent[3].contains("two"));
    }
}
