use std::io::Write;
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration;

use serde_json::{Value, json};
use tiny_http::{Header, Response, Server};

fn ciro() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ciro"));
    cmd.env_remove("SUBQ_API_KEY")
        .env_remove("CIRO_CONFIG")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd
}

fn spawn(cmd: &mut Command, context: &str) -> Child {
    let mut child = cmd.spawn().unwrap();
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(context.as_bytes()).unwrap();
    }
    child
}

const EXAMPLE: &str = include_str!("../examples/subq.yaml");

fn fails(cmd: &mut Command, expected: &str) {
    let output = cmd.output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success() && output.stdout.is_empty(),
        "{output:?}"
    );
    assert!(
        stderr.contains(expected),
        "expected {expected:?} in {stderr:?}"
    );
}

fn json_report(output: &Output) -> Value {
    assert!(output.status.success(), "{output:?}");
    let line = std::str::from_utf8(&output.stdout).unwrap();
    assert!(
        line.ends_with('\n') && line.lines().count() == 1,
        "{line:?}"
    );
    serde_json::from_str(line).unwrap()
}

#[test]
fn json_requires_a_request() {
    for flag in ["--config-path", "--check-config"] {
        fails(ciro().args(["--json", flag]), "cannot be used");
    }
}

#[test]
fn config_path_needs_no_config() {
    let root = std::env::current_dir().unwrap().join("missing-config-dir");
    let isolated = || {
        let mut cmd = ciro();
        cmd.env("HOME", &root).env("XDG_CONFIG_HOME", &root);
        cmd
    };
    let output = isolated()
        .env("CIRO_CONFIG", "invalid")
        .arg("--config-path")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let path = String::from_utf8(output.stdout).unwrap();
    let path = std::path::Path::new(path.trim_end());
    assert!(path.is_absolute() && path.ends_with("ciro/config.yaml"));
    #[cfg(target_os = "linux")]
    assert_eq!(path, root.join("ciro/config.yaml"));
    #[cfg(unix)]
    fails(isolated().arg("--check-config"), path.to_str().unwrap());
}

#[cfg(unix)]
#[test]
fn non_utf8_config_is_not_treated_as_missing() {
    use std::os::unix::ffi::OsStrExt;
    fails(
        ciro()
            .env("CIRO_CONFIG", std::ffi::OsStr::from_bytes(b"\xff"))
            .arg("--check-config"),
        "CIRO_CONFIG is not valid UTF-8",
    );
}

fn without_limits() -> String {
    EXAMPLE
        .replace("    limits: *limits", "")
        .replace("      max_tokens: 1024", "")
}

#[test]
fn dry_run_is_silent_by_default_and_needs_no_credentials() {
    for yaml in [EXAMPLE, &without_limits()] {
        let output = ciro()
            .env("CIRO_CONFIG", yaml)
            .args(["--dry", "brief", "hello"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(output.stdout.is_empty() && output.stderr.is_empty());
    }
    fails(ciro().args(["--dry", "--check-config"]), "cannot be used");
}

#[test]
fn dry_json_reports_estimates_without_credentials_or_request_contents() {
    let output = ciro()
        .env("CIRO_CONFIG", EXAMPLE)
        .args(["--dry", "--json", "brief", "hello world"])
        .output()
        .unwrap();
    assert_eq!(
        json_report(&output),
        json!({
            "type": "dry_run", "target": "brief", "provider": "subq", "model": "subq-savant-1.5",
            "estimate": {
                "input_tokens": 2, "budgeted_input_tokens": 3, "max_tokens": 1024,
                "limits": {"context": 4194304, "input": 3872000, "output": 128000, "margin_percent": 15}
            }
        })
    );
    assert!(output.stderr.is_empty());
    fails(
        ciro()
            .env("CIRO_CONFIG", EXAMPLE.replace("input: 3872000", "input: 1"))
            .args(["--dry", "--json", "brief", "hello world"]),
        "input limit",
    );
}

#[test]
fn dry_json_estimates_even_without_limits() {
    let output = ciro()
        .env("CIRO_CONFIG", without_limits())
        .args(["--dry", "--json", "brief", "hello"])
        .output()
        .unwrap();
    assert_eq!(
        json_report(&output)["estimate"],
        json!({
            "input_tokens": 1, "budgeted_input_tokens": 1, "max_tokens": null,
            "limits": {"context": null, "input": null, "output": null, "margin_percent": 0}
        })
    );
}

#[test]
fn dry_stats_use_the_requested_cap_and_report_overflow_before_failing() {
    for (window, expected, success) in [
        ("4194304", "4194304 (0.0%), 4193277 tokens remaining", true),
        ("128001", "128001 (100.0%), 2 tokens over", false),
    ] {
        let output = ciro()
            .env("CIRO_CONFIG", EXAMPLE.replace("4194304", window))
            .args([
                "--dry",
                "--stats",
                if success { "brief" } else { "savant" },
                "hello world",
            ])
            .output()
            .unwrap();
        assert_eq!(output.status.success(), success, "{output:?}");
        assert!(output.stdout.is_empty());
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(
            stderr.contains("Estimated input: 2 tokens\nWith 15% margin: 3 tokens"),
            "{stderr}"
        );
        assert!(stderr.contains(expected), "{stderr}");
        if !success {
            assert!(stderr.contains("exceeds context window"));
        }
    }
}

#[test]
fn dry_stats_count_the_full_message_without_limits() {
    let child = spawn(
        ciro().env("CIRO_CONFIG", without_limits()).args([
            "--dry",
            "--stats",
            "review@brief",
            "hello",
        ]),
        "code",
    );
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    let tokenizer = bpe_openai::o200k_base();
    let count = tokenizer.count("Review the supplied code for correctness and maintainability.\nCite the file and function for each finding. Prioritize concrete bugs.\n")
        + tokenizer.count("<context>\ncode\n</context>\n\nhello");
    assert!(
        stderr.contains(&format!("Estimated input: {count} tokens")),
        "{stderr}"
    );
    assert!(stderr.contains("Output cap: not set"));
}

#[test]
fn oversized_requests_fail_before_resolving_credentials() {
    for (yaml, expected) in [
        (EXAMPLE.replace("input: 3872000", "input: 1"), "input limit"),
        (
            EXAMPLE.replace("context: 4194304", "context: 128001"),
            "context window",
        ),
        (
            EXAMPLE.replace("max_tokens: 1024", "max_tokens: 128001"),
            "output limit",
        ),
    ] {
        fails(
            ciro()
                .env("CIRO_CONFIG", yaml)
                .args(["savant", "This is longer than one token"]),
            expected,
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
    for (from, to, expected) in [
        ("provider: subq", "provider: unknown", "unknown provider"),
        (
            "engine: openai",
            "engine: nonexistent",
            "invalid provider 'subq'",
        ),
        ("  subq:", "  '':", "invalid provider name"),
        ("brief:", "' brief':", "invalid profile name"),
        ("review:", "'code review':", "invalid prompt name"),
        (
            "max_tokens: 1024",
            "max_tokens: nope",
            "max_tokens: invalid type",
        ),
        ("provider: subq", "typo: subq", "typo"),
        ("model_name: *savant", "typo: *savant", "model_name"),
        ("model_name: *savant", "model_name: ' '", "empty model"),
        ("brief:", "bad@name:", "invalid profile name"),
        ("review:", "' ':", "invalid prompt name"),
        (
            "input: 3872000",
            "input: 0",
            "token limits must be positive",
        ),
        (
            "max_tokens: 1024",
            "max_tokens: 0",
            "max_tokens must be positive",
        ),
        ("context: 4194304", "context: 128000", "leave input space"),
    ] {
        fails(
            ciro()
                .env("CIRO_CONFIG", EXAMPLE.replace(from, to))
                .arg("--check-config"),
            expected,
        );
    }
    for (yaml, expected) in [
        ("{providers: {}, profiles: {}}", "no profiles configured"),
        (
            "{providers: {}, profiles: {p: {provider: x, model: 1}}}",
            "invalid type",
        ),
    ] {
        fails(
            ciro().env("CIRO_CONFIG", yaml).arg("--check-config"),
            expected,
        );
    }
    for file in ["nonexistent.yaml", "Cargo.toml"] {
        fails(
            ciro()
                .env("CIRO_CONFIG", EXAMPLE)
                .args(["--config", file, "--check-config"]),
            file,
        );
    }
}

#[test]
fn offline_checks_identify_invalid_unused_providers_by_key() {
    let mut config: Value = serde_saphyr::from_str(EXAMPLE).unwrap();
    let mut conflicting_auth = config["providers"]["subq"].clone();
    let mut empty_catalog = conflicting_auth.clone();
    conflicting_auth["auth"] = json!({"command": "unused"});
    empty_catalog["dynamic_models"] = json!(false);
    empty_catalog["models"] = json!([]);
    for invalid in [conflicting_auth, empty_catalog] {
        config["providers"]["other"] = invalid;
        fails(
            ciro()
                .env("CIRO_CONFIG", config.to_string())
                .arg("--check-config"),
            "invalid provider 'other'",
        );
    }
}

#[test]
fn omitting_the_question_requires_both_instructions_and_context() {
    for (target, context, success) in [
        ("savant", "code", false),
        ("review@savant", " \n", false),
        ("review@savant", "code", true),
    ] {
        let child = spawn(
            ciro().env("CIRO_CONFIG", EXAMPLE).args(["--dry", target]),
            context,
        );
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.success(), success, "{output:?}");
        if !success {
            assert!(
                String::from_utf8_lossy(&output.stderr)
                    .contains("pipe context on stdin with a system prompt")
            );
        }
    }
}

#[test]
fn request_errors_identify_the_failing_stage() {
    for (args, expected) in [
        (&["savant"][..], "provide a question"),
        (&["review@savant"], "pipe context"),
        (
            &["savant", "question", "-f", "src/main.rs"],
            "cannot be used",
        ),
        (
            &["savant", "-f", "missing.txt"],
            "failed to read missing.txt",
        ),
        (&["@savant"], "invalid target"),
        (&["review@"], "invalid target"),
        (&["review@@savant"], "invalid target"),
        (&["missing@savant"], "unknown prompt 'missing'"),
        (&["missing"], "unknown profile 'missing'"),
        (&["savant", "question"], "failed to load provider 'subq'"),
    ] {
        fails(ciro().env("CIRO_CONFIG", EXAMPLE).args(args), expected);
    }
}

fn exchange(cmd: &mut Command, context: &str, events: &[Value]) -> (Value, Output) {
    let data: String = events
        .iter()
        .map(|event| format!("data: {event}\n\n"))
        .collect();
    let response = Response::from_string(data + "data: [DONE]\n\n")
        .with_header(Header::from_bytes("Content-Type", "text/event-stream").unwrap());
    exchange_response(cmd, context, response)
}

fn exchange_response(
    cmd: &mut Command,
    context: &str,
    response: Response<impl std::io::Read>,
) -> (Value, Output) {
    let server = Server::http("127.0.0.1:0").unwrap();
    let config = json!({
        "providers": {"local": {
            "name": "local", "display_name": "Test", "engine": "openai_compatible",
            "base_url": format!("http://{}/v1", server.server_addr()),
            "models": [], "requires_auth": false, "timeout_seconds": 5, "future_field": true
        }},
        "profiles": {
            "plain": {"provider": "local", "model": "example"},
            "p": {"provider": "local", "model": {
                "model_name": "example", "max_tokens": 512, "future_field": true,
                "request_params": {"custom_key": "{cache_key}", "second_key": "{cache_key}", "fixed": "literal"}
            }}
        },
        "prompts": {"review": "Review the code."}
    });
    cmd.env("CIRO_CONFIG", config.to_string())
        .env("NO_PROXY", "*");
    let mut child = spawn(cmd, context);
    let Some(mut req) = server.recv_timeout(Duration::from_secs(10)).unwrap() else {
        let _ = child.kill();
        panic!("no local request: {:?}", child.wait_with_output().unwrap());
    };
    let body: Value = serde_json::from_reader(req.as_reader()).unwrap();
    req.respond(response).unwrap();
    (body, child.wait_with_output().unwrap())
}

#[test]
fn json_preserves_text_and_reports_final_usage() {
    let (body, output) = exchange(
        ciro().args(["--json", "review@p"]),
        "private context",
        &[
            json!({"choices":[{"index":0,"delta":{"content":" \"hello\"\n"}}]}),
            json!({"choices":[{"index":0,"delta":{"content":"🌍\\ "},"finish_reason":"stop"}]}),
            json!({"model":"example", "choices":[], "usage":{
                "prompt_tokens":12, "completion_tokens":2, "total_tokens":14,
                "prompt_tokens_details":{"cached_tokens":0}
            }}),
        ],
    );
    assert_eq!(body["stream"], true);
    let report = json_report(&output);
    assert!(output.stderr.is_empty());
    assert_eq!(
        report,
        json!({
            "type": "response", "target": "review@p", "provider": "local", "model": "example",
            "text": " \"hello\"\n🌍\\ ", "duration_ms": report["duration_ms"].as_u64().unwrap(),
            "usage": {
                "input_tokens": 12, "output_tokens": 2, "total_tokens": 14,
                "cache_read_input_tokens": 0, "cache_write_input_tokens": null
            }
        })
    );
}

#[test]
fn json_keeps_stats_on_stderr_and_unknown_counts_null() {
    let (_, output) = exchange(
        ciro().args(["--json", "--stats", "plain", "question"]),
        "",
        &[json!({"choices":[{"index":0,"delta":{"content":"OK"},"finish_reason":"stop"}]})],
    );
    let report = json_report(&output);
    assert_eq!(report["text"], "OK");
    assert!(
        report["usage"]
            .as_object()
            .unwrap()
            .values()
            .all(Value::is_null)
    );
    assert!(String::from_utf8_lossy(&output.stderr).starts_with("Input: n/a"));
}

#[test]
fn json_never_publishes_invalid_or_partial_answers() {
    for (text, last, error) in [
        (
            "partial",
            json!({"error":{"message":"interrupted"}}),
            "interrupted",
        ),
        (
            "partial",
            json!({"choices":[{"index":0,"delta":{},"finish_reason":"length"}]}),
            "token limit",
        ),
        (
            " \n",
            json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}),
            "no text",
        ),
    ] {
        let (_, output) = exchange(
            ciro().args(["--json", "plain", "question"]),
            "",
            &[
                json!({"choices":[{"index":0,"delta":{"content":text}}]}),
                last,
            ],
        );
        assert!(
            !output.status.success() && output.stdout.is_empty(),
            "{output:?}"
        );
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(error),
            "{output:?}"
        );
    }
}

#[test]
fn request_failure_names_the_provider() {
    let (_, output) = exchange_response(
        ciro().args(["plain", "question"]),
        "",
        Response::from_string(r#"{"error":{"message":"too much context"}}"#).with_status_code(413),
    );
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("failed to start request to provider 'local'"),
        "{stderr}"
    );
    assert!(stderr.contains("too much context"), "{stderr}");
}

#[test]
fn stream_failure_preserves_partial_output_and_error() {
    let (_, output) = exchange(
        ciro().args(["plain", "question"]),
        "",
        &[
            json!({"choices":[{"index":0,"delta":{"content":"partial"}}]}),
            json!({"error":{"message":"stream interrupted"}}),
        ],
    );
    assert!(!output.status.success());
    assert_eq!(output.stdout, b"partial");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("failed to stream provider response"),
        "{stderr}"
    );
    assert!(stderr.contains("stream interrupted"), "{stderr}");
}

#[test]
fn whitespace_is_streamed_but_is_not_an_answer() {
    for (answer, success) in [("", false), ("ok", true)] {
        let (_, output) = exchange(
            ciro().args(["plain", "question"]),
            "",
            &[
                json!({"choices":[{"index":0,"delta":{"content":" "}}]}),
                json!({"choices":[{"index":0,"delta":{"content":answer}}]}),
                json!({"choices":[{"index":0,"delta":{"content":"\n"},"finish_reason":"stop"}]}),
            ],
        );
        assert_eq!(output.status.success(), success, "{output:?}");
        assert_eq!(output.stdout, format!(" {answer}\n").as_bytes());
        if !success {
            assert!(String::from_utf8_lossy(&output.stderr).contains("provider returned no text"));
        }
    }
}

#[test]
fn empty_and_truncated_streams_fail_but_report_usage() {
    for (reason, error) in [("stop", "no text"), ("length", "token limit")] {
        let (_, output) = exchange(
            ciro().args(["--stats", "p", "question"]),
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
        assert!(
            stderr.starts_with("Input: 12  Cached: 0 (0.0%)"),
            "{stderr}"
        );
    }
}

fn request(args: &[&str], context: &str, usage: Value) -> (Value, String) {
    let (body, output) = exchange(
        ciro().args(args),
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

#[cfg(unix)]
#[test]
fn terminal_skips_stdin_and_separates_stats_from_answer() {
    use std::io::{BufRead, BufReader};
    let events = [json!({"choices":[{"index":0,"delta":{"content":"OK"},"finish_reason":"stop"}]})];
    for redirect in [false, true] {
        let tty = nix::pty::openpty(None, None).unwrap();
        let stdout = if redirect {
            Stdio::piped()
        } else {
            tty.slave.try_clone().unwrap().into()
        };
        let (_, output) = exchange(
            ciro()
                .args(["--stats", "plain", "question"])
                .stdin(tty.slave.try_clone().unwrap())
                .stdout(stdout)
                .stderr(tty.slave),
            "",
            &events,
        );
        assert!(output.status.success());
        let mut lines = BufReader::new(std::fs::File::from(tty.master)).lines();
        if redirect {
            assert_eq!(output.stdout, b"OK");
        } else {
            assert_eq!(lines.next().unwrap().unwrap(), "OK");
        }
        assert!(lines.next().unwrap().unwrap().starts_with("Input:"));
    }
}

#[test]
fn zero_or_inconsistent_input_has_no_cache_percentage() {
    for (input, cached) in [(0, 0), (3, 5)] {
        let usage = json!({"prompt_tokens":input, "completion_tokens":1, "prompt_tokens_details":{"cached_tokens":cached}});
        let (body, stats) = request(&["--stats", "plain", "question"], "  ", usage);
        assert_eq!(body["model"], "example");
        assert_eq!(body["messages"][1]["content"], "question");
        assert!(
            stats.starts_with(&format!("Input: {input}  Cached: {cached}  Output: 1")),
            "{stats}"
        );
    }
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
    assert_eq!(a["custom_key"], a["second_key"]);
    assert_eq!(a["custom_key"], b["custom_key"]);
    let (c, stats) = request(&["--stats", "review@p"], "    code", Value::Null);
    assert!(stats.contains("Cached: n/a"));
    assert_eq!(c["messages"][0]["content"], "Review the code.");
    assert_ne!(a["custom_key"], c["custom_key"]);
    let (d, _) = request(&["p", "question"], "different code", Value::Null);
    assert_ne!(a["custom_key"], d["custom_key"]);
}
