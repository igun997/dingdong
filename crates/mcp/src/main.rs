//! dingdong-mcp — newline-delimited JSON-RPC 2.0 over stdio (MCP).
//! Reads the same SQLite file as the daemon, so it works even when the
//! daemon is down.

use std::io::{BufRead, Write};

use anyhow::Result;
use dingdong_core::{Event, ListQuery, Source, Store};
use serde_json::{Value, json};

const PROTOCOL: &str = "2025-06-18";

fn main() -> Result<()> {
    let db = std::env::var_os("DINGDONG_DB")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(dingdong_core::default_db_path);
    let store = Store::open(&db)?;

    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            write(&mut out, &err(Value::Null, -32700, "parse error"))?;
            continue;
        };
        if let Some(resp) = handle(&store, &msg) {
            write(&mut out, &resp)?;
        }
    }
    Ok(())
}

fn write(out: &mut impl Write, v: &Value) -> Result<()> {
    writeln!(out, "{v}")?;
    out.flush()?;
    Ok(())
}

fn ok(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn err(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// `None` for notifications (no `id`).
fn handle(store: &Store, msg: &Value) -> Option<Value> {
    let id = msg.get("id")?.clone();
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    Some(match method {
        "initialize" => {
            // Echo the client's version when we can't do better; the shape is stable.
            let v = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(PROTOCOL);
            ok(
                id,
                json!({
                    "protocolVersion": v,
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "dingdong", "version": env!("CARGO_PKG_VERSION")},
                    "instructions": "Recent GitHub, GitLab and Jira events captured by dingdong. Call list_events to see what happened, mark_read once handled."
                }),
            )
        }
        "ping" => ok(id, json!({})),
        "tools/list" => ok(id, json!({"tools": tools()})),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(Value::Null);
            match call(store, name, &args) {
                Ok(text) => ok(id, json!({"content": [{"type": "text", "text": text}]})),
                Err(CallErr::Unknown) => err(id, -32602, &format!("unknown tool: {name}")),
                Err(CallErr::Failed(m)) => ok(
                    id,
                    json!({"isError": true, "content": [{"type": "text", "text": m}]}),
                ),
            }
        }
        _ => err(id, -32601, "method not found"),
    })
}

fn tools() -> Value {
    json!([
        {
            "name": "list_events",
            "description": "List captured GitHub/GitLab/Jira events, newest first.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "source": {"type": "string", "enum": ["github", "gitlab", "jira"]},
                    "unread_only": {"type": "boolean", "default": false},
                    "since_id": {"type": "integer", "description": "only events with a larger id"},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 500, "default": 20}
                }
            },
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "unread_summary",
            "description": "Unread event counts per source.",
            "inputSchema": {"type": "object", "properties": {}},
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "mark_read",
            "description": "Mark events read (clears the island badge). Omit ids to mark everything read.",
            "inputSchema": {
                "type": "object",
                "properties": {"ids": {"type": "array", "items": {"type": "integer"}}}
            }
        }
    ])
}

enum CallErr {
    Unknown,
    Failed(String),
}

impl<E: std::fmt::Display> From<E> for CallErr {
    fn from(e: E) -> Self {
        CallErr::Failed(e.to_string())
    }
}

fn call(store: &Store, name: &str, args: &Value) -> Result<String, CallErr> {
    match name {
        "list_events" => {
            let source = match args.get("source").and_then(Value::as_str) {
                None => None,
                Some(s) => Some(
                    Source::parse(s)
                        .ok_or_else(|| CallErr::Failed(format!("unknown source: {s}")))?,
                ),
            };
            let q = ListQuery {
                source,
                unread_only: args
                    .get("unread_only")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                since_id: args.get("since_id").and_then(Value::as_i64),
                limit: Some(args.get("limit").and_then(Value::as_u64).unwrap_or(20) as usize),
            };
            let events = store.list(&q)?;
            if events.is_empty() {
                return Ok("no events".into());
            }
            Ok(events.iter().map(render).collect::<Vec<_>>().join("\n"))
        }
        "unread_summary" => {
            let counts = store.unread_counts()?;
            if counts.is_empty() {
                return Ok("no unread events".into());
            }
            Ok(counts
                .iter()
                .map(|(s, n)| format!("{}: {n}", s.as_str()))
                .collect::<Vec<_>>()
                .join("\n"))
        }
        "mark_read" => {
            let ids: Vec<i64> = args
                .get("ids")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_i64).collect())
                .unwrap_or_default();
            Ok(format!("marked {} event(s) read", store.mark_read(&ids)?))
        }
        _ => Err(CallErr::Unknown),
    }
}

fn render(e: &Event) -> String {
    let mut s = format!(
        "#{} [{}] {}{} — {}",
        e.id,
        e.source.as_str(),
        if e.read { "" } else { "● " },
        e.kind,
        e.title
    );
    if let Some(r) = &e.repo {
        s.push_str(&format!(" ({r})"));
    }
    if let Some(b) = &e.body {
        s.push_str(&format!("\n    {b}"));
    }
    if let Some(u) = &e.url {
        s.push_str(&format!("\n    {u}"));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rpc(store: &Store, v: Value) -> Value {
        handle(store, &v).unwrap()
    }

    #[test]
    fn lists_and_marks_over_rpc() {
        let store = Store::open_in_memory().unwrap();
        store
            .insert(Event {
                id: 0,
                source: Source::Jira,
                kind: "issue_created".into(),
                title: "Ann created ABC-1".into(),
                body: None,
                actor: None,
                repo: None,
                url: None,
                ts_ms: 1,
                read: false,
            })
            .unwrap();

        let r = rpc(
            &store,
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_events","arguments":{"unread_only":true}}}),
        );
        assert!(
            r["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("ABC-1")
        );

        let r = rpc(
            &store,
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"mark_read","arguments":{}}}),
        );
        assert_eq!(r["result"]["content"][0]["text"], "marked 1 event(s) read");

        let r = rpc(
            &store,
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"list_events","arguments":{"source":"nope"}}}),
        );
        assert_eq!(r["result"]["isError"], true);

        assert!(
            handle(
                &store,
                &json!({"jsonrpc":"2.0","method":"notifications/initialized"})
            )
            .is_none()
        );
        assert_eq!(
            rpc(
                &store,
                json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"x"}})
            )["error"]["code"],
            -32602
        );
    }
}
