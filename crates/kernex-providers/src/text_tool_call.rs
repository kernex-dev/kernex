//! Recovers tool calls a model wrote into its answer as text.
//!
//! Qwen3-Coder calls a tool in this form:
//!
//! ```text
//! <tool_call>
//! <function=read>
//! <parameter=file_path>
//! src/main.rs
//! </parameter>
//! </function>
//! </tool_call>
//! ```
//!
//! It sometimes leaves out the opening `<tool_call>`. Ollama then does not
//! recognise the call and returns it as part of the answer, which would end
//! the run with nothing done.

use crate::tools::ToolDef;
use serde_json::{Map, Value};

const FUNCTION: &str = "<function=";
const FUNCTION_END: &str = "</function>";
const PARAMETER: &str = "<parameter=";
const PARAMETER_END: &str = "</parameter>";
const CALL: &str = "<tool_call>";
const CALL_END: &str = "</tool_call>";

/// A tool call found in an answer.
#[derive(Debug, PartialEq)]
pub(crate) struct TextToolCall {
    pub name: String,
    pub arguments: Value,
}

/// Split an answer that ends in tool calls into the prose before them and
/// the calls.
///
/// `None` unless the calls start on their own line, run to a final
/// `</tool_call>`, and name only offered tools and their parameters. An
/// answer that shows the syntax, in a code block or mid-text, stays an answer.
pub(crate) fn split_tool_calls<'a>(
    text: &'a str,
    offered: &[ToolDef],
) -> Option<(&'a str, Vec<TextToolCall>)> {
    let end = text.trim_end();
    if !end.ends_with(CALL_END) {
        return None;
    }
    end.match_indices(FUNCTION).find_map(|(at, _)| {
        let before = &end[..at];
        let line_start = before.rfind('\n').map_or(0, |i| i + 1);
        if !before[line_start..].trim().is_empty() || inside_code_block(before) {
            return None;
        }
        let calls = parse_calls(&end[at..], offered)?;
        let prose = before.trim_end();
        Some((prose.strip_suffix(CALL).unwrap_or(prose).trim_end(), calls))
    })
}

fn inside_code_block(before: &str) -> bool {
    before
        .lines()
        .filter(|line| line.trim_start().starts_with("```"))
        .count()
        % 2
        == 1
}

/// Parse calls that take up all of `rest`.
fn parse_calls(mut rest: &str, offered: &[ToolDef]) -> Option<Vec<TextToolCall>> {
    let mut calls = Vec::new();
    loop {
        let (call, after) = parse_call(rest, offered)?;
        calls.push(call);
        let after = after.trim_start();
        let after = after.strip_prefix(CALL_END).unwrap_or(after).trim_start();
        if after.is_empty() {
            return Some(calls);
        }
        rest = after.strip_prefix(CALL).unwrap_or(after).trim_start();
    }
}

fn parse_call<'a>(text: &'a str, offered: &[ToolDef]) -> Option<(TextToolCall, &'a str)> {
    let (name, mut rest) = text.strip_prefix(FUNCTION)?.split_once('>')?;
    let tool = offered.iter().find(|tool| tool.name == name)?;
    let mut arguments = Map::new();
    loop {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix(FUNCTION_END) {
            let call = TextToolCall {
                name: name.to_string(),
                arguments: Value::Object(arguments),
            };
            return Some((call, after));
        }
        let (key, after) = rest.strip_prefix(PARAMETER)?.split_once('>')?;
        let schema = tool.parameters.get("properties")?.get(key)?;
        let (raw, after) = split_value(after)?;
        let repeated = arguments.insert(key.to_string(), typed(raw, schema)?);
        if repeated.is_some() {
            return None;
        }
        rest = after;
    }
}

/// The value up to the `</parameter>` that another parameter or the end of
/// the function follows, so that a value may contain the tag itself.
fn split_value(text: &str) -> Option<(&str, &str)> {
    text.match_indices(PARAMETER_END).find_map(|(at, tag)| {
        let after = &text[at + tag.len()..];
        let next = after.trim_start();
        if !next.starts_with(PARAMETER) && !next.starts_with(FUNCTION_END) {
            return None;
        }
        // The format puts one line break on each side of the value. Any
        // other whitespace belongs to it.
        let value = &text[..at];
        let value = value.strip_prefix('\n').unwrap_or(value);
        Some((value.strip_suffix('\n').unwrap_or(value), after))
    })
}

/// The value in the type its schema asks for. `None` when it does not fit.
fn typed(raw: &str, schema: &Value) -> Option<Value> {
    let value = || serde_json::from_str::<Value>(raw.trim()).ok();
    match schema.get("type").and_then(Value::as_str) {
        Some("integer") => value().filter(|v| v.is_i64() || v.is_u64()),
        Some("number") => value().filter(Value::is_number),
        Some("boolean") => match raw.trim() {
            "true" | "True" => Some(Value::Bool(true)),
            "false" | "False" => Some(Value::Bool(false)),
            _ => None,
        },
        Some("array") => value().filter(Value::is_array),
        Some("object") => value().filter(Value::is_object),
        _ => Some(Value::String(raw.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tools() -> Vec<ToolDef> {
        let mut defs = crate::tools::builtin_tool_defs();
        defs.push(ToolDef {
            name: "typed".into(),
            description: String::new(),
            parameters: json!({"type": "object", "properties": {
                "count": {"type": "integer"},
                "deep": {"type": "boolean"},
                "items": {"type": "array"},
            }}),
        });
        defs
    }

    fn call(name: &str, arguments: Value) -> TextToolCall {
        TextToolCall {
            name: name.into(),
            arguments,
        }
    }

    #[test]
    fn a_call_without_its_opening_tag_is_recovered() {
        // As qwen3-coder:30b answered through Ollama 0.30.10.
        let text = "Let me first read that file.\n\n<function=read>\n<parameter=file_path>\ninventory/pricing.py\n</parameter>\n</function>\n</tool_call>";
        let (prose, calls) = split_tool_calls(text, &tools()).unwrap();
        assert_eq!(prose, "Let me first read that file.");
        assert_eq!(
            calls,
            [call("read", json!({"file_path": "inventory/pricing.py"}))]
        );
    }

    #[test]
    fn several_calls_keep_their_order() {
        let text = "<tool_call>\n<function=bash>\n<parameter=command>\nls\n</parameter>\n</function>\n</tool_call>\n<tool_call>\n<function=read>\n<parameter=file_path>\na.txt\n</parameter>\n</function>\n</tool_call>\n";
        let (prose, calls) = split_tool_calls(text, &tools()).unwrap();
        assert_eq!(prose, "");
        assert_eq!(
            calls,
            [
                call("bash", json!({"command": "ls"})),
                call("read", json!({"file_path": "a.txt"})),
            ]
        );
    }

    #[test]
    fn a_value_keeps_its_indentation_blank_lines_and_tags() {
        let text = "<function=write>\n<parameter=file_path>\na.xml\n</parameter>\n<parameter=content>\n\n    <a></parameter> b\n\n</parameter>\n</function>\n</tool_call>";
        let (_, calls) = split_tool_calls(text, &tools()).unwrap();
        assert_eq!(
            calls[0].arguments,
            json!({"file_path": "a.xml", "content": "\n    <a></parameter> b\n"})
        );
    }

    #[test]
    fn values_take_the_type_of_the_schema() {
        let text = "<function=typed>\n<parameter=count>\n3\n</parameter>\n<parameter=deep>\nTrue\n</parameter>\n<parameter=items>\n[\"a\"]\n</parameter>\n</function>\n</tool_call>";
        let (_, calls) = split_tool_calls(text, &tools()).unwrap();
        assert_eq!(
            calls[0].arguments,
            json!({"count": 3, "deep": true, "items": ["a"]})
        );
        let wrong =
            "<function=typed>\n<parameter=count>\nmany\n</parameter>\n</function>\n</tool_call>";
        assert_eq!(split_tool_calls(wrong, &tools()), None);
    }

    #[test]
    fn an_answer_that_is_not_a_call_stays_an_answer() {
        let block =
            "<function=bash>\n<parameter=command>\nls\n</parameter>\n</function>\n</tool_call>";
        for text in [
            "All done.".to_string(),
            // Shown, not called.
            format!("The syntax is:\n```\n{block}\n```"),
            format!("The syntax is:\n```\n{block}"),
            format!("Models write `{block}"),
            format!("{block}\nThat is how a call looks."),
            // Cut off, unknown tool, unknown parameter, repeated parameter.
            "<function=bash>\n<parameter=command>\nrm -r build".to_string(),
            block.replace("bash", "no_such_tool"),
            block.replace("=command", "=cmd"),
            block.replace(
                "</function>",
                "<parameter=command>\npwd\n</parameter>\n</function>",
            ),
        ] {
            assert_eq!(split_tool_calls(&text, &tools()), None, "{text}");
        }
    }
}
