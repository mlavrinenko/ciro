//! Local Chat Completions fixture for manual CLI testing. Run `just mock [port]`.
use std::io::{self, Write};
use std::time::Duration;

use serde_json::{Value, json};
use tiny_http::{Method, Request, Response, Server};

const MODELS: [&str; 5] = ["echo", "empty", "truncated", "error", "slow"];

fn main() -> anyhow::Result<()> {
    let port = std::env::args()
        .nth(1)
        .map(|p| p.parse::<u16>())
        .transpose()?
        .unwrap_or(0);
    let server = Server::http(("127.0.0.1", port)).map_err(anyhow::Error::from_boxed)?;
    let addr = server.server_addr().to_ip().unwrap();
    let config = json!({
        "default": "fake/echo",
        "providers": {"fake": {
            "engine": "openai", "base_url": format!("http://{addr}/v1"), "requires_auth": false,
            "models": MODELS.map(|model_name| json!({"model_name": model_name})),
            "schema_request_params": {"response_format": {
                "type": "json_schema",
                "json_schema": {"name": "response", "strict": true, "schema": "{schema}"}
            }}
        }}
    });
    std::fs::create_dir_all("target")?;
    let path = format!("target/mock-{}.json", addr.port());
    std::fs::write(&path, serde_json::to_string_pretty(&config)?)?;
    println!("Listening on http://{addr}/v1 (Ctrl-C to stop)");
    println!("Models: fake/{}", MODELS.join(", fake/"));
    println!("cargo run --locked --quiet -- -c {path} -- hello");
    for request in server.incoming_requests() {
        if let Err(error) = respond(request) {
            eprintln!("{error}");
        }
    }
    Ok(())
}

fn respond(mut request: Request) -> io::Result<()> {
    if request.method() != &Method::Post || request.url() != "/v1/chat/completions" {
        return request.respond(Response::empty(404));
    }
    let Ok(body) = serde_json::from_reader::<_, Value>(request.as_reader()) else {
        return request.respond(Response::empty(400));
    };
    let model = body["model"].as_str().unwrap_or_default();
    let text = match model {
        "echo" | "slow" => body["messages"]
            .as_array()
            .and_then(|messages| messages.last())
            .and_then(|message| message["content"].as_str())
            .unwrap_or_default(),
        "empty" => "",
        "truncated" => "partial",
        "error" => {
            return request.respond(
                Response::from_string(r#"{"error":{"message":"simulated request failure"}}"#)
                    .with_status_code(400),
            );
        }
        _ => return request.respond(Response::empty(404)),
    };
    let reason = if model == "truncated" {
        "length"
    } else {
        "stop"
    };
    let first = json!({"choices":[{"index":0,"delta":{"content":text}}]});
    let last = json!({"choices":[{"index":0,"delta":{},"finish_reason":reason}]});
    let usage = json!({"model":model,"choices":[],"usage":{"prompt_tokens":10,"completion_tokens":2,"total_tokens":12}});
    let end = format!("data: {first}\n\ndata: {last}\n\ndata: {usage}\n\ndata: [DONE]\n\n");
    if model != "slow" {
        return request.respond(Response::from_string(end).with_header(
            tiny_http::Header::from_bytes("Content-Type", "text/event-stream").unwrap(),
        ));
    }
    // Flush an actual SSE event before the delay, not just a delayed HTTP response.
    let start = "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Waiting... \"}}]}\n\n";
    let mut out = request.into_writer();
    write!(
        out,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\n\r\n{start}",
        start.len() + end.len()
    )?;
    out.flush()?;
    std::thread::sleep(Duration::from_secs(2));
    out.write_all(end.as_bytes())?;
    out.flush()
}
