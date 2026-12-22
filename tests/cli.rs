use std::io::Write;
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use serde_json::{Value, json};
use tiny_http::{Header, Response, Server};

fn ciro() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ciro"));
    cmd.env_remove("SUBQ_API_KEY").env_remove("CIRO_CONFIG");
    cmd
}

#[test]
fn config_path_needs_no_config() {
    let root = std::env::current_dir().unwrap().join("missing-config-dir");
    let output = ciro()
        .env("CIRO_CONFIG", "invalid")
        .env("XDG_CONFIG_HOME", &root)
        .arg("--config-path")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let path = String::from_utf8(output.stdout).unwrap();
    let path = std::path::Path::new(path.trim_end());
    assert!(path.is_absolute() && path.ends_with("ciro/config.yaml"));
    #[cfg(target_os = "linux")]
    assert_eq!(path, root.join("ciro/config.yaml"));
}

#[test]
fn oversized_requests_fail_before_resolving_credentials() {
    let example = include_str!("../examples/subq.yaml");
    for (yaml, expected) in [
        (example.replace("input: 3872000", "input: 1"), "input limit"),
        (
            example.replace("context: 4194304", "context: 128001"),
            "context window",
        ),
        (
            example.replace("max_tokens: 1024", "max_tokens: 128001"),
            "output limit",
        ),
    ] {
        let output = ciro()
            .env("CIRO_CONFIG", yaml)
            .args(["savant", "This is longer than one token"])
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(expected),
            "{output:?}"
        );
    }
}

#[test]
fn file_wins_over_environment_without_credentials() {
    let output = ciro()
        .env("CIRO_CONFIG", "invalid")
        .args(["--config", "examples/subq.yaml", "--check-config"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty());
}

#[test]
fn invalid_explicit_sources_never_fall_back() {
    let valid = include_str!("../examples/subq.yaml");
    for (yaml, expected) in [
        (
            valid.replace("provider: subq", "provider: unknown"),
            "unknown provider",
        ),
        (
            valid.replace("engine: openai", "engine: nonexistent"),
            "invalid provider",
        ),
        (valid.replace("provider: subq", "typo: subq"), "typo"),
        (
            valid.replace("model_name: *savant", "typo: *savant"),
            "model_name",
        ),
    ] {
        let output = ciro()
            .env("CIRO_CONFIG", yaml)
            .arg("--check-config")
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(expected),
            "{output:?}"
        );
    }
    let output = ciro()
        .env("CIRO_CONFIG", valid)
        .args(["--config", "nonexistent.yaml", "--check-config"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("nonexistent.yaml"));
}

#[test]
fn requires_instructions_and_unambiguous_question() {
    for args in [
        vec!["savant"],
        vec!["savant", "question", "-f", "src/main.rs"],
        vec!["missing@savant"],
    ] {
        let output = ciro()
            .env("CIRO_CONFIG", include_str!("../examples/subq.yaml"))
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(!String::from_utf8_lossy(&output.stderr).contains("SUBQ_API_KEY"));
    }
}

fn exchange(args: &[&str], context: &str, events: &[Value]) -> (Value, Output) {
    let server = Server::http("127.0.0.1:0").unwrap();
    let config = json!({
        "providers": {"local": {
            "name": "local", "display_name": "Test", "engine": "openai_compatible",
            "base_url": format!("http://{}/v1", server.server_addr()),
            "models": [], "requires_auth": false, "future_field": true
        }},
        "profiles": {"p": {"provider": "local", "model": {
            "model_name": "example", "max_tokens": 512, "future_field": true,
            "request_params": {"custom_key": "{cache_key}", "fixed": "literal"}
        }}},
        "prompts": {"review": "Review the code."}
    });
    let mut child = ciro()
        .env("CIRO_CONFIG", config.to_string())
        .env("NO_PROXY", "*")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(context.as_bytes())
        .unwrap();
    let Some(mut req) = server.recv_timeout(Duration::from_secs(10)).unwrap() else {
        let _ = child.kill();
        panic!("no local request: {:?}", child.wait_with_output().unwrap());
    };
    let body: Value = serde_json::from_reader(req.as_reader()).unwrap();
    let data: String = events
        .iter()
        .map(|event| format!("data: {event}\n\n"))
        .collect();
    req.respond(
        Response::from_string(data + "data: [DONE]\n\n")
            .with_header(Header::from_bytes("Content-Type", "text/event-stream").unwrap()),
    )
    .unwrap();
    (body, child.wait_with_output().unwrap())
}

#[test]
fn empty_and_truncated_streams_fail_but_report_usage() {
    for (reason, error) in [("stop", "no text"), ("length", "token limit")] {
        let (_, output) = exchange(
            &["--stats", "p", "question"],
            "",
            &[
                json!({"model":"example", "choices":[{"index":0,"delta":{},"finish_reason":reason}]}),
                json!({"choices":[], "usage":{"prompt_tokens":12, "completion_tokens":10, "prompt_tokens_details":{"cached_tokens":0}}}),
            ],
        );
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains(error), "{stderr}");
        assert!(stderr.contains("Cached: 0 (0.0%)"), "{stderr}");
    }
}

fn request(args: &[&str], context: &str, usage: Value) -> (Value, String) {
    let (body, output) = exchange(
        args,
        context,
        &[
            json!({"choices":[{"index":0,"delta":{"content":"O"}}]}),
            json!({"choices":[{"index":0,"delta":{"content":"K"},"finish_reason":"stop"}]}),
            json!({"model":"example", "choices":[], "usage":usage}),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"OK");
    (body, String::from_utf8(output.stderr).unwrap())
}

#[test]
fn stable_prefix_across_processes_and_usage_only_on_stderr() {
    let usage = json!({"prompt_tokens": 10, "completion_tokens": 2, "total_tokens": 12,
        "prompt_tokens_details": {"cached_tokens": 8}});
    let (a, stats) = request(&["--stats", "p", "src/main.rs"], "    code", usage);
    assert!(
        stats.contains("Input: 10  Cached: 8 (80.0%)  Output: 2"),
        "{stats}"
    );
    assert_eq!(a["fixed"], "literal");
    assert_eq!(a["max_tokens"], 512);
    assert_eq!(
        a["messages"][1]["content"],
        "<context>\n    code\n</context>\n\nsrc/main.rs"
    );
    let (b, stderr) = request(&["p", "-f", "src/main.rs"], "    code", Value::Null);
    assert!(stderr.is_empty());
    assert!(
        b["messages"][1]["content"]
            .as_str()
            .unwrap()
            .ends_with(include_str!("../src/main.rs").trim_end())
    );
    assert_eq!(a["custom_key"].as_str().unwrap().len(), 64);
    assert_eq!(a["custom_key"], b["custom_key"]);
    let (c, stats) = request(&["--stats", "review@p"], "    code", Value::Null);
    assert!(stats.contains("Cached: n/a"));
    assert_eq!(c["messages"][0]["content"], "Review the code.");
    assert_ne!(a["custom_key"], c["custom_key"]);
    let (d, _) = request(&["p", "question"], "different code", Value::Null);
    assert_ne!(a["custom_key"], d["custom_key"]);
}
