//! Minimal MCP server on stdio: newline-delimited JSON-RPC 2.0, one tool
//! (`audit_url`). Only stdout carries protocol messages.

use crate::types::Viewport;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// Newest first; the client's requested version is echoed when supported.
const PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

pub async fn serve() -> std::io::Result<()> {
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut stdout = tokio::io::stdout();
    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        if let Some(resp) = handle(&line).await {
            stdout.write_all(format!("{resp}\n").as_bytes()).await?;
            stdout.flush().await?;
        }
    }
    Ok(())
}

/// Handles one message. Returns None for notifications (no `id`).
async fn handle(line: &str) -> Option<Value> {
    let msg: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => return Some(error(Value::Null, -32700, format!("parse error: {e}"))),
    };
    let id = msg.get("id")?.clone();
    let method = msg["method"].as_str().unwrap_or_default();
    let params = &msg["params"];
    let result = match method {
        "initialize" => {
            let requested = params["protocolVersion"].as_str().unwrap_or_default();
            let version = PROTOCOL_VERSIONS
                .into_iter()
                .find(|v| *v == requested)
                .unwrap_or(PROTOCOL_VERSIONS[0]);
            Ok(json!({
                "protocolVersion": version,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "ui-lint", "version": env!("CARGO_PKG_VERSION") },
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": [tool()] })),
        "tools/call" => call_tool(params).await,
        _ => Err((-32601, format!("method not found: {method}"))),
    };
    Some(match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message)) => error(id, code, message),
    })
}

fn error(id: Value, code: i64, message: String) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn tool() -> Value {
    json!({
        "name": "audit_url",
        "description": "Audit a web page's layout in headless Chrome without screenshots. Returns compact JSON: {url, summary:{errors,warnings}, issues:[{viewport,rule,severity,selector,detail}]}. Rules: horizontal-overflow, element-overlap, text-truncation, touch-target-small, low-contrast, alignment-drift, image-distortion.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "url": {
                    "type": "string",
                    "description": "Page to audit, e.g. http://localhost:3000 or file:///abs/path.html"
                },
                "viewports": {
                    "type": "array",
                    "items": { "type": "string", "pattern": "^[0-9]+[xX][0-9]+$" },
                    "description": format!("WIDTHxHEIGHT list. Default: {}", crate::DEFAULT_VIEWPORTS.replace(',', ", "))
                }
            },
            "required": ["url"]
        }
    })
}

/// Audit results and tool failures are both returned as tool results (the
/// latter with `isError`) so the calling model can read and correct them.
async fn call_tool(params: &Value) -> Result<Value, (i64, String)> {
    let name = params["name"].as_str().unwrap_or_default();
    if name != "audit_url" {
        return Err((-32602, format!("unknown tool: {name}")));
    }
    let text_result = |text: String, is_error: bool| json!({ "content": [{ "type": "text", "text": text }], "isError": is_error });
    let invalid = |msg: String| {
        let err = json!({ "error": msg, "hint": "pass {\"url\": \"http://...\", \"viewports\": [\"390x844\"]}" });
        Ok(text_result(err.to_string(), true))
    };

    let args = &params["arguments"];
    let Some(url) = args["url"].as_str() else {
        return invalid("missing required argument 'url'".into());
    };
    let viewports: Vec<Viewport> = match &args["viewports"] {
        Value::Null => default_viewports(),
        Value::Array(list) if list.is_empty() => default_viewports(),
        Value::Array(list) => {
            let parsed: Result<Vec<Viewport>, String> = list
                .iter()
                .map(|v| v.as_str().unwrap_or_default().parse())
                .collect();
            match parsed {
                Ok(v) => v,
                Err(e) => return invalid(e),
            }
        }
        _ => return invalid("'viewports' must be an array of WIDTHxHEIGHT strings".into()),
    };

    Ok(match crate::audit(url, &viewports).await {
        Ok(report) => text_result(serde_json::to_string(&report).unwrap_or_default(), false),
        Err(e) => text_result(e.to_json().to_string(), true),
    })
}

fn default_viewports() -> Vec<Viewport> {
    crate::DEFAULT_VIEWPORTS
        .split(',')
        .filter_map(|v| v.parse().ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn call(msg: Value) -> Option<Value> {
        handle(&msg.to_string()).await
    }

    #[tokio::test]
    async fn initialize_negotiates_version() {
        let r = call(json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05"}}))
            .await
            .unwrap();
        assert_eq!(r["id"], 1);
        assert_eq!(r["result"]["protocolVersion"], "2024-11-05");
        assert_eq!(r["result"]["serverInfo"]["name"], "ui-lint");
        let r = call(json!({"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"1999-01-01"}}))
            .await
            .unwrap();
        assert_eq!(r["result"]["protocolVersion"], PROTOCOL_VERSIONS[0]);
    }

    #[tokio::test]
    async fn notifications_get_no_response() {
        assert!(
            call(json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
                .await
                .is_none()
        );
    }

    #[tokio::test]
    async fn lists_audit_url_tool() {
        let r = call(json!({"jsonrpc":"2.0","id":"a","method":"tools/list"}))
            .await
            .unwrap();
        let tools = r["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0]["name"], "audit_url");
        assert_eq!(tools[0]["inputSchema"]["required"], json!(["url"]));
    }

    #[tokio::test]
    async fn protocol_errors() {
        let r = handle("{not json").await.unwrap();
        assert_eq!(r["error"]["code"], -32700);
        let r = call(json!({"jsonrpc":"2.0","id":3,"method":"nope"}))
            .await
            .unwrap();
        assert_eq!(r["error"]["code"], -32601);
        let r =
            call(json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"other"}}))
                .await
                .unwrap();
        assert_eq!(r["error"]["code"], -32602);
    }

    #[tokio::test]
    async fn bad_arguments_are_tool_errors() {
        for args in [
            json!({}),
            json!({"url": "http://x", "viewports": ["390"]}),
            json!({"url": "http://x", "viewports": "390x844"}),
        ] {
            let r = call(json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"audit_url","arguments":args}}))
                .await
                .unwrap();
            assert_eq!(r["result"]["isError"], true, "{args}");
            let text = r["result"]["content"][0]["text"].as_str().unwrap();
            assert!(serde_json::from_str::<Value>(text).unwrap()["error"].is_string());
        }
    }
}
