use std::io::Write;
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration;

use serde_json::{Value, json};
use tiny_http::{Header, Response, Server};

const SECRET: &str = "sk-ciro-secret-value-123";
const EXAMPLE: &str = include_str!("../res/config.yaml");

fn ciro() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ciro"));
    cmd.env_remove("SUBQ_API_KEY")
        .env_remove("CIRO_CONFIG")
        .env_remove("CIRO_COMPLETE");
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd
}

fn temp_root(name: &str) -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!("ciro-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn isolated(root: &std::path::Path) -> Command {
    let mut cmd = ciro();
    cmd.env("HOME", root).env("XDG_CONFIG_HOME", root);
    cmd
}

fn spawn(cmd: &mut Command, context: &str) -> Child {
    let mut child = cmd.spawn().unwrap();
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(context.as_bytes()).unwrap();
    }
    child
}

fn run_stdin(args: &[&str], config: &str, context: &str) -> Output {
    spawn(ciro().env("CIRO_CONFIG", config).args(args), context)
        .wait_with_output()
        .unwrap()
}

fn run(args: &[&str], config: &str) -> Output {
    ciro()
        .env("CIRO_CONFIG", config)
        .args(args)
        .output()
        .unwrap()
}

fn plain_ok(args: &[&str], config: &str) -> String {
    let output = run(args, config);
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    String::from_utf8(output.stdout).unwrap()
}

fn plain_err(args: &[&str], config: &str) -> String {
    let output = run(args, config);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.starts_with("error: "), "{stderr:?}");
    stderr
}

fn fails(args: &[&str], config: &str, expected: &str) {
    let stderr = plain_err(args, config);
    assert!(
        stderr.contains(expected),
        "expected {expected:?} in {stderr:?}"
    );
}

fn example_json() -> Value {
    serde_saphyr::from_str(EXAMPLE).unwrap()
}

fn schema_file(name: &str, contents: &str) -> std::path::PathBuf {
    let path = temp_root(name).join("schema.json");
    std::fs::write(&path, contents).unwrap();
    path
}

fn answer_schema() -> Value {
    json!({
        "type": "object",
        "properties": {"answer": {"type": "string"}},
        "required": ["answer"],
        "additionalProperties": false
    })
}

fn with_alias() -> String {
    format!(
        "{EXAMPLE}\naliases:\n  sqs: subq/subq-savant-1.5?reasoning_effort=low&max_tokens=1024\n"
    )
}

fn no_limits() -> String {
    let mut config = example_json();
    config["providers"]["subq"]["models"][0]
        .as_object_mut()
        .unwrap()
        .remove("limits");
    config["aliases"] = json!({"sqs": "subq/subq-savant-1.5"});
    config.to_string()
}

fn normalize_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clap_err(args: &[&str], expected: &[&str]) -> String {
    let output = run(args, EXAMPLE);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.starts_with("error: "), "{stderr:?}");
    for part in expected {
        assert!(stderr.contains(part), "expected {part:?} in {stderr:?}");
    }
    stderr
}

fn json_report(output: &Output) -> Value {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    let line = std::str::from_utf8(&output.stdout).unwrap();
    assert!(line.ends_with('\n') && line.lines().count() == 1);
    serde_json::from_str(line).unwrap()
}

fn json_ok(args: &[&str], config: &str) -> Value {
    json_report(&run(args, config))
}

fn assert_json_error(output: &Output, code: &str, expected: &str) -> Value {
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let stderr = std::str::from_utf8(&output.stderr).unwrap();
    assert_eq!(stderr.lines().count(), 1, "{stderr:?}");
    let error: Value = serde_json::from_str(stderr.trim_end()).unwrap();
    assert_eq!(error["type"], "error");
    assert_eq!(error["code"], code, "{error}");
    assert!(error.get("prompt").is_none());
    assert!(error.get("cache_key").is_none());
    let started = matches!(
        code,
        "request_failed"
            | "invalid_response"
            | "empty_response"
            | "output_limit_reached"
            | "stream_failed"
            | "output_failed"
    );
    assert_eq!(error["usage"].is_object(), started, "{error}");
    assert_eq!(error["duration_ms"].is_u64(), started, "{error}");
    assert_eq!(
        error.get("estimate").is_some(),
        matches!(code, "input_limit_exceeded" | "context_limit_exceeded"),
        "{error}"
    );
    let message = error["message"].as_str().unwrap();
    assert!(message.contains(expected), "{message:?}");
    error
}

fn json_error(args: &[&str], config: &str, code: &str, expected: &str) -> Value {
    assert_json_error(&run(args, config), code, expected)
}

fn exchange(cmd: &mut Command, context: &str, events: &[Value]) -> (Value, Output) {
    let mut data: String = events.iter().map(|e| format!("data: {e}\n\n")).collect();
    data += "data: [DONE]\n\n";
    let response = Response::from_string(data)
        .with_header(Header::from_bytes("Content-Type", "text/event-stream").unwrap());
    exchange_response(cmd, context, response)
}

fn exchange_response(
    cmd: &mut Command,
    context: &str,
    response: Response<impl std::io::Read>,
) -> (Value, Output) {
    let server = Server::http("127.0.0.1:0").unwrap();
    let base_url = format!("http://{}/v1", server.server_addr());
    let config = json!({
        "default": "plain",
        "aliases": {
            "plain": "local/example",
            "p": "local/example?reasoning_effort=low&max_tokens=512&temperature=0.25&label=a%26b&flag=true"
        },
        "providers": {"local": {
            "engine": "openai", "base_url": base_url,
            "requires_auth": false, "timeout_seconds": 5, "future_field": true,
            "schema_request_params": {
                "response_format": {
                    "type": "json_schema",
                    "json_schema": {
                        "name": "answer",
                        "schema": "{schema}",
                        "nested": ["{schema}", {"literal": "{schema}"}]
                    }
                }
            },
            "models": [
                {"model_name": "bare"},
                {"model_name": "example", "request_params": {"custom_key": "{cache_key}",
                    "second_key": "{cache_key}", "reasoning_effort": "medium", "fixed": "literal"}}
            ]
        }}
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

fn request(args: &[&str], context: &str, usage: Value) -> (Value, String) {
    let events = [
        json!({"choices":[{"index":0,"delta":{"content":"O"}}]}),
        json!({"choices":[{"index":0,"delta":{"content":"K"},"finish_reason":"stop"}]}),
        json!({"model":"example", "choices":[], "usage":usage}),
    ];
    let (body, output) = exchange(ciro().args(args), context, &events);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"OK");
    (body, String::from_utf8(output.stderr).unwrap())
}

#[test]
fn no_arguments_print_help_without_reading_config() {
    let root = temp_root("help");
    let output = isolated(&root)
        .env("CIRO_CONFIG", "invalid")
        .output()
        .unwrap();
    assert!(output.status.success() && output.stderr.is_empty());
    let help = ciro().arg("--help").output().unwrap();
    assert!(help.status.success() && help.stderr.is_empty());
    assert_eq!(output.stdout, help.stdout);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("--install [<PATH>]"), "{text}");
    let output = isolated(&root)
        .env("CIRO_CONFIG", "invalid")
        .arg("--json")
        .output()
        .unwrap();
    assert_json_error(&output, "missing_question", "provide a non-empty question");
    let output = isolated(&root)
        .env("CIRO_CONFIG", "invalid")
        .args(["-c", "custom.yaml"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("provide a non-empty question"), "{stderr}");
}

#[cfg(unix)]
#[test]
fn missing_user_config_never_falls_back_to_the_bundled_config() {
    let root = temp_root("config-lifecycle");
    let dry = isolated(&root)
        .args(["--dry", "--json", "question"])
        .output()
        .unwrap();
    let error = assert_json_error(&dry, "io_error", "ciro --install");

    let installed = isolated(&root)
        .args(["--install", "--json"])
        .output()
        .unwrap();
    let report = json_report(&installed);
    let path = report["path"].as_str().unwrap();
    assert!(error["message"].as_str().unwrap().contains(path));
    let output = isolated(&root)
        .args(["--dry", "--json", "--", "why", "the", "sky", "is", "blue?"])
        .output()
        .unwrap();
    let report = json_report(&output);
    assert_eq!(report["alias"], Value::Null);
    assert_eq!(report["model"], "subq-savant-1.5");
    assert_eq!(
        report["estimate"]["input_tokens"],
        bpe_openai::o200k_base().count("why the sky is blue?")
    );

    std::fs::remove_file(path).unwrap();
    let live = isolated(&root)
        .args(["missing.txt", "question"])
        .output()
        .unwrap();
    assert_eq!(live.status.code(), Some(1));
    assert!(live.stdout.is_empty());
    let stderr = String::from_utf8(live.stderr).unwrap();
    assert!(
        stderr.contains(path) && stderr.contains("ciro --install"),
        "{stderr}"
    );
}

#[test]
fn install_writes_bundled_config_to_default_or_custom_path() {
    let root = temp_root("install-default");
    let output = isolated(&root)
        .env("CIRO_CONFIG", "invalid")
        .arg("--install")
        .output()
        .unwrap();
    assert!(output.status.success() && output.stderr.is_empty());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let path = std::path::Path::new(
        stdout
            .trim_end()
            .strip_prefix("Installed config to ")
            .unwrap(),
    );
    assert!(path.is_absolute() && path.ends_with("ciro/config.yaml"));
    assert_eq!(std::fs::read_to_string(path).unwrap(), EXAMPLE);

    let root = temp_root("install-custom");
    let target = root.join("nested/dir/config.yaml");
    let output = ciro()
        .args(["--install", target.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(output.status.success() && output.stderr.is_empty());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("Installed config to {}\n", target.display())
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), EXAMPLE);

    let root = temp_root("install-attached");
    let output = ciro()
        .current_dir(&root)
        .arg("--install=local/config.yaml")
        .output()
        .unwrap();
    assert!(output.status.success() && output.stderr.is_empty());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "Installed config to local/config.yaml\n"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("local/config.yaml")).unwrap(),
        EXAMPLE
    );

    let root = temp_root("install-relative");
    let output = ciro()
        .current_dir(&root)
        .arg("--install=config.yaml")
        .output()
        .unwrap();
    assert!(output.status.success() && output.stderr.is_empty());
    assert_eq!(
        std::fs::read_to_string(root.join("config.yaml")).unwrap(),
        EXAMPLE
    );
}

#[test]
fn install_dry_shows_planned_path_without_touching_filesystem() {
    let root = temp_root("install-dry");
    let target = root.join("missing/config.yaml");
    let output = ciro()
        .args(["--install", target.to_str().unwrap(), "--dry"])
        .output()
        .unwrap();
    assert!(output.status.success() && output.stderr.is_empty());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("Would install config to {}\n", target.display())
    );
    assert!(!root.join("missing").exists());
}

#[test]
fn install_json_reports_path_and_dry_flag() {
    let root = temp_root("install-json");
    let target = root.join("machine.yaml");
    let output = ciro()
        .args(["--json", "--install", target.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(
        json_report(&output),
        json!({"type": "install", "path": target.to_str().unwrap(), "dry": false})
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), EXAMPLE);

    let dry_target = root.join("would.yaml");
    let output = ciro()
        .args(["--json", "--install", dry_target.to_str().unwrap(), "--dry"])
        .output()
        .unwrap();
    assert_eq!(
        json_report(&output),
        json!({"type": "install", "path": dry_target.to_str().unwrap(), "dry": true})
    );
    assert!(!dry_target.exists());
}

#[test]
fn install_refuses_to_overwrite_existing_path_even_when_dry() {
    let root = temp_root("install-exists");
    let target = root.join("config.yaml");
    std::fs::write(&target, "keep").unwrap();
    for extra in [&[][..], &["--dry"][..]] {
        let output = ciro()
            .arg("--install")
            .arg(target.to_str().unwrap())
            .args(extra)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert_eq!(
            String::from_utf8(output.stderr).unwrap(),
            format!("error: config already exists at {}\n", target.display())
        );
    }
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "keep");
    let error = json_error(
        &["--json", "--install", target.to_str().unwrap()],
        EXAMPLE,
        "io_error",
        "config already exists at",
    );
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains(target.to_str().unwrap())
    );
}

#[test]
fn install_reports_filesystem_failures() {
    let root = temp_root("install-fail");
    let blocker = root.join("blocker");
    std::fs::write(&blocker, "not a directory").unwrap();
    let target = blocker.join("config.yaml");
    let output = ciro()
        .args(["--install", target.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("failed to create") && stderr.contains(blocker.to_str().unwrap()),
        "{stderr}"
    );
    let target = root.join("x".repeat(300));
    let output = ciro()
        .args(["--install", target.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("failed to write"), "{stderr}");
}

#[cfg(unix)]
#[test]
fn non_utf8_config_is_not_treated_as_missing() {
    use std::os::unix::ffi::OsStrExt;
    let mut cmd = ciro();
    cmd.env("CIRO_CONFIG", std::ffi::OsStr::from_bytes(b"\xff"))
        .args(["--dry", "question"]);
    let output = cmd.output().unwrap();
    assert!(!output.status.success() && output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(stderr, "error: CIRO_CONFIG is not valid UTF-8\n");
}

#[test]
fn dry_always_prints_human_report_and_needs_no_credentials() {
    let text = normalize_whitespace(&plain_ok(
        &["--dry", "-m", "sqs", "hello world"],
        &with_alias(),
    ));
    assert!(text.contains("Alias sqs"));
    assert!(text.contains("Provider subq"));
    assert!(text.contains("Model subq-savant-1.5"));
    assert!(text.contains("Estimated input 2"));
    assert!(text.contains("Budgeted input 3 (15% margin)"));
    assert!(text.contains("Input limit 3,872,000"));
    assert!(text.contains("Output cap 1,024"));
    assert!(text.contains("Context 1,027 / 4,194,304 (0.0%), 4,193,277 tokens remaining"));
    assert!(!text.contains("Prompt"));
    let yaml = EXAMPLE.replace("4194304", "128004");
    let text = plain_ok(&["--dry", "hello world"], &yaml);
    assert!(text.contains("1 token remaining"));
    let config = no_limits();
    let text = normalize_whitespace(&plain_ok(&["--dry", "-m", "sqs", "hello"], &config));
    assert!(text.contains("Estimated input 1"));
    assert!(text.contains("Output cap not set (no tokens reserved)"));
    assert!(!text.contains("Budgeted input") && !text.contains("Context"));
}

#[test]
fn dry_prints_report_before_failing_over_budget_checks() {
    let yaml = EXAMPLE.replace("context: 4194304", "context: 128001");
    let output = run(&["--dry", "hello world"], &yaml);
    assert!(!output.status.success(), "{output:?}");
    let text = normalize_whitespace(&String::from_utf8(output.stdout).unwrap());
    assert!(text.contains("Output cap 128,000"));
    assert!(text.contains("Context 128,003 / 128,001 (100.0%), 2 tokens over"));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("exceeds context window 128001"), "{stderr}");
    let yaml = with_alias().replace("input: 3872000", "input: 1");
    let output = run(&["--dry", "-m", "sqs", "hello world"], &yaml);
    assert!(!output.status.success(), "{output:?}");
    let text = normalize_whitespace(&String::from_utf8(output.stdout).unwrap());
    assert!(text.contains("Estimated input 2"));
    assert!(text.contains("Budgeted input 3 (15% margin)"));
    assert!(text.contains("Output cap 1,024"));
    assert!(text.contains("4,193,277 tokens remaining"));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("exceeds input limit 1"), "{stderr}");
}

#[test]
fn json_budget_errors_preserve_the_full_estimate() {
    let args = ["--json", "--dry", "-m", "sqs", "hello world"];
    let yaml = with_alias().replace("input: 3872000", "input: 1");
    let error = json_error(&args, &yaml, "input_limit_exceeded", "input limit 1");
    let mut expected = json_ok(&args, &with_alias())["estimate"].take();
    expected["limits"]["input"] = json!(1);
    assert_eq!(error["estimate"], expected);
}

#[test]
fn dry_json_reports_estimates_without_credentials() {
    let report = json_ok(
        &["--json", "--dry", "-m", "sqs", "hello world"],
        &with_alias(),
    );
    let key = report["cache_key"].as_str().unwrap();
    assert_eq!(key.len(), 64);
    let expected = json!({"type": "dry", "alias": "sqs",
        "provider": "subq", "model": "subq-savant-1.5",
        "prompt": "hello world", "cache_key": key,
        "estimate": {"input_tokens": 2, "budgeted_input_tokens": 3, "max_tokens": 1024,
            "limits": {"context": 4194304, "input": 3872000, "output": 128000, "margin_percent": 15}}});
    assert_eq!(report, expected);
    let config = no_limits();
    let report = json_ok(&["--dry", "-m", "sqs", "hello", "--json"], &config);
    let expected = json!({"type": "dry", "alias": "sqs",
        "provider": "subq", "model": "subq-savant-1.5",
        "prompt": "hello", "cache_key": key,
        "estimate": {"input_tokens": 1, "budgeted_input_tokens": 1, "max_tokens": null,
            "limits": {"context": null, "input": null, "output": null, "margin_percent": 0}}});
    assert_eq!(report, expected);
}

#[test]
fn question_and_input_errors_are_local() {
    for args in [
        &["--json"][..],
        &["--json", "-c", "custom.yaml"][..],
        &["--json", "--dry"][..],
        &["--json", "  "],
        &["--json", "res/config.yaml", "--"],
        &["--json", "--"],
        &["--json", "-"],
    ] {
        json_error(
            args,
            EXAMPLE,
            "missing_question",
            "provide a non-empty question",
        );
    }
    json_error(
        &["--json", "-m", "missing", "missing.txt", "q"],
        EXAMPLE,
        "unknown_model",
        "unknown model",
    );
    json_error(
        &["--json", "missing.txt", "q"],
        EXAMPLE,
        "io_error",
        "missing.txt",
    );
    json_error(
        &["--json", "q"],
        EXAMPLE,
        "provider_unavailable",
        "provider 'subq'",
    );
    clap_err(&["--dry", "-", "-", "q"], &["stdin"]);
}

#[test]
fn oversized_live_ask_fails_before_resolving_credentials() {
    for (from, to, code, expected) in [
        (
            "input: 3872000",
            "input: 1",
            "input_limit_exceeded",
            "input limit 1",
        ),
        (
            "context: 4194304",
            "context: 128001",
            "context_limit_exceeded",
            "window 128001",
        ),
    ] {
        let yaml = EXAMPLE.replace(from, to);
        let question = "hello world";
        let stderr = plain_err(&[question], &yaml);
        assert!(stderr.contains(expected), "{stderr:?}");
        assert!(!stderr.contains("failed to load provider"), "{stderr:?}");
        let live = json_error(&["--json", question], &yaml, code, expected);
        let dry = json_error(&["--json", "--dry", question], &yaml, code, expected);
        assert_eq!(live, dry);
        assert_eq!(live["estimate"]["input_tokens"], 2);
        assert_eq!(live["estimate"]["budgeted_input_tokens"], 3);
        assert_eq!(live["estimate"]["max_tokens"], 128000);
    }
}

#[test]
fn validates_all_models_and_providers_offline() {
    let mut templated = example_json();
    templated["providers"]["subq"]["base_url"] = json!("${CIRO_TEST_HOST}/v1");
    templated["providers"]["subq"]["env_vars"] =
        json!([{"name": "CIRO_TEST_HOST", "required": true}]);
    plain_ok(&["--dry", "q"], &templated.to_string());
    let fixture = EXAMPLE.replace(
        "        request_params:",
        "        max_tokens: 1024\n        request_params:",
    );
    for (from, to, expected) in [
        (
            "default: subq/subq-savant-1.5",
            "default: absent",
            "unknown default model",
        ),
        (
            "- model_name: deepseek-flash",
            "- model_name: deepseek-flash\n      - model_name: deepseek-flash",
            "duplicate model",
        ),
        (
            "default: subq/subq-savant-1.5",
            "default: subq/subq-savant-1.5\nprompts: {}",
            "unknown field",
        ),
        (
            "default: subq/subq-savant-1.5",
            "default: subq/subq-savant-1.5\nprofiles: {}",
            "unknown field",
        ),
        ("engine: openai", "name: subq", "remove 'name'"),
        ("engine: openai", "dynamic_models: false", "dynamic_models"),
        ("max_tokens: 1024", "system: prompt", "system"),
        ("engine: openai", "engine: nonexistent", "invalid provider"),
        ("engine: openai", "", "invalid provider"),
        ("https://api.subq.ai/v1", "not-a-url", "invalid base_url"),
        ("https://api.subq.ai/v1", "file:///tmp", "HTTP or HTTPS"),
        ("https://api.subq.ai/v1", "${HOST}/v1", "invalid base_url"),
        ("  subq:", "  '':", "invalid provider name"),
        (
            "model_name: deepseek-flash",
            "model_name: ' '",
            "invalid model name",
        ),
        ("max_tokens: 1024", "max_tokens: nope", "invalid type"),
        ("input: 3872000", "input: 0", "must be positive"),
        ("max_tokens: 1024", "max_tokens: 0", "must be positive"),
        (
            "max_tokens: 1024",
            "max_tokens: 128001",
            "exceeds output limit",
        ),
        ("context: 4194304", "context: 1024", "leave input space"),
    ] {
        let yaml = fixture.replace(from, to);
        assert_ne!(yaml, fixture, "mutation {from:?} did not apply");
        fails(&["--dry", "q"], &yaml, expected);
    }
    fails(
        &["--dry", "q"],
        "{default: x, providers: {}}",
        "no models configured",
    );
    for file in ["nonexistent.yaml", "Cargo.toml"] {
        fails(&["--config", file, "--dry", "q"], EXAMPLE, file);
    }
    let mut config = example_json();
    let mut other = config["providers"]["subq"].clone();
    other["auth"] = json!({"command": "unused"});
    config["providers"]["other"] = other;
    fails(
        &["--dry", "q"],
        &config.to_string(),
        "invalid provider 'other'",
    );
}

#[test]
fn config_errors_do_not_quote_nearby_credentials() {
    let config = json!({
        "providers": {"bad": {"headers": {"Authorization": format!("Bearer {SECRET}")}}},
        "default": "bad"
    })
    .to_string();
    let error = json_error(
        &["--json", "--dry", "q"],
        &config,
        "invalid_config",
        "providers.bad",
    );
    assert!(!error.to_string().contains(SECRET));
}

#[test]
fn request_params_cannot_override_the_effective_output_cap() {
    for params in [
        json!({"max_tokens": 200000}),
        json!({"max_completion_tokens": 200000}),
        json!({"max_output_tokens": 200000}),
        json!({"options": {"num_predict": -1}}),
    ] {
        let mut config = example_json();
        config["providers"]["subq"]["models"][0]["request_params"] = params;
        fails(
            &["--dry", "q"],
            &config.to_string(),
            "model 'subq/subq-savant-1.5': use max_tokens",
        );
    }
}

#[test]
fn config_override_takes_priority_over_inline_config() {
    let report = json_ok(
        &["--json", "--dry", "q", "-c", "res/config.yaml"],
        "invalid",
    );
    assert_eq!(report["alias"], Value::Null);
    let config = EXAMPLE.replace(
        "default: subq/subq-savant-1.5",
        "default: deepseek/deepseek-flash",
    );
    let report = json_ok(&["--json", "--dry", "q"], &config);
    assert_eq!(report["provider"], "deepseek");
    assert_eq!(report["model"], "deepseek-flash");
}

#[test]
fn cli_usage_errors_and_completion_use_flags_not_subcommands() {
    for args in [
        &["--stats", "--json", "question"][..],
        &["--stats", "--dry", "question"][..],
        &["--question-file", "file", "question"][..],
        &["--prompt", "review", "question"][..],
        &["--install", "--model", "m"][..],
        &["--install", "--stats"][..],
        &["--install", "--config", "res/config.yaml"][..],
        &["--install", "somewhere.yaml", "question"][..],
        &["--install", "--", "question"][..],
    ] {
        let output = run(args, EXAMPLE);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
    }
    let output = ciro()
        .env("CIRO_COMPLETE", "bash")
        .env("_CLAP_COMPLETE_INDEX", "1")
        .env("_CLAP_IFS", "\n")
        .args(["--", "ciro", "--"])
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    let candidates = String::from_utf8(output.stdout).unwrap();
    for flag in [
        "--dry",
        "--json",
        "--stats",
        "--model",
        "--config",
        "--install",
    ] {
        assert!(candidates.contains(flag), "missing {flag}: {candidates}");
    }
}

#[test]
fn files_and_stdin_keep_their_order_with_both_question_forms() {
    let expected = format!(
        "<context>\n<file path=\"res/config.yaml\">\n{EXAMPLE}\n</file>\n<file path=\"/dev/stdin\">\npiped\n\n</file>\n<file path=\"Cargo.toml\">\n{}\n</file>\n</context>\n\nProofread it",
        include_str!("../Cargo.toml")
    );
    for args in [
        &["res/config.yaml", "-", "Cargo.toml", "Proofread it"][..],
        &[
            "res/config.yaml",
            "-",
            "Cargo.toml",
            "--",
            "Proofread",
            "it",
        ],
    ] {
        let (body, _) = request(args, "piped\n", Value::Null);
        assert_eq!(body["messages"][1]["content"], expected);
        assert_eq!(body["messages"][1]["role"], "user");
        let mut dry = vec!["--dry", "--json"];
        dry.extend_from_slice(args);
        let report = json_report(&run_stdin(&dry, EXAMPLE, "piped\n"));
        assert_eq!(
            report["estimate"]["input_tokens"],
            bpe_openai::o200k_base().count(&expected)
        );
    }
}

#[test]
fn last_positional_is_literal_even_when_it_names_a_file() {
    let (body, _) = request(&["res/config.yaml", "Cargo.toml"], "", Value::Null);
    assert_eq!(
        body["messages"][1]["content"],
        format!(
            "<context>\n<file path=\"res/config.yaml\">\n{EXAMPLE}\n</file>\n</context>\n\nCargo.toml"
        )
    );
}

#[test]
fn context_raw_newline_question_only_and_stdin_selection() {
    let (body, _) = request(
        &["--model", "plain", "--", "--json", "q"],
        "raw\n",
        Value::Null,
    );
    assert_eq!(
        body["messages"][1]["content"],
        "<context>\n<file path=\"/dev/stdin\">\nraw\n\n</file>\n</context>\n\n--json q"
    );
    let (body, _) = request(
        &[
            "--model",
            "local/bare",
            "--",
            "why",
            "the",
            "sky",
            "is",
            "blue?",
        ],
        " \n",
        Value::Null,
    );
    assert_eq!(body["model"], "bare");
    assert!(body.get("reasoning_effort").is_none());
    assert_eq!(body["messages"][1]["content"], "why the sky is blue?");
    let (body, _) = request(
        &["--model", "plain", "res/config.yaml", "question"],
        "ignored",
        Value::Null,
    );
    assert!(
        !body["messages"][1]["content"]
            .as_str()
            .unwrap()
            .contains("/dev/stdin")
    );
}

#[test]
fn dry_preview_matches_the_sent_prompt_and_cache_key() {
    let server = Server::http("127.0.0.1:0").unwrap();
    let mut config = example_json();
    let provider = &mut config["providers"]["subq"];
    provider["base_url"] = json!(format!("http://{}/v1", server.server_addr()));
    provider["requires_auth"] = json!(false);
    provider["headers"] = json!({"x-static": SECRET});
    let model = &mut provider["models"][0];
    model["request_headers"] = json!({"x-route": "{cache_key}", "x-literal": "prefix-{cache_key}"});
    model["request_params"]["literal"] = json!("{cache_key}-suffix");
    let dry = |config: &Value| {
        let output = run_stdin(
            &["--dry", "--json", "--", "review", "this"],
            &config.to_string(),
            "code",
        );
        let report = json_report(&output);
        assert!(!report.to_string().contains(SECRET));
        report
    };
    let preview = dry(&config);
    let key = preview["cache_key"].as_str().unwrap();
    assert_eq!(key.len(), 64);
    let send = |config: &Value, flags: &[&str], expected_route: &str| {
        let child = spawn(
            ciro()
                .env("CIRO_CONFIG", config.to_string())
                .env("NO_PROXY", "*")
                .args(flags)
                .args(["--", "review", "this"]),
            "code",
        );
        let mut req = server
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .unwrap();
        let header = |name| {
            req.headers()
                .iter()
                .find(|h| h.field.equiv(name))
                .unwrap()
                .value
                .as_str()
        };
        assert_eq!(header("x-route"), expected_route);
        assert_eq!(header("x-static"), SECRET);
        assert_eq!(header("x-literal"), "prefix-{cache_key}");
        let body: Value = serde_json::from_reader(req.as_reader()).unwrap();
        assert_eq!(body["messages"][1]["content"], preview["prompt"]);
        assert!(body.get("request_headers").is_none());
        let event = json!({"choices":[{"index":0,"delta":{"content":"OK"}}]});
        let response = Response::from_string(format!("data: {event}\n\ndata: [DONE]\n\n"))
            .with_header(Header::from_bytes("Content-Type", "text/event-stream").unwrap());
        req.respond(response).unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(!String::from_utf8_lossy(&output.stdout).contains(key));
        body
    };
    let body = send(&config, &[], key);
    assert_eq!(body["prompt_cache_key"], key);
    assert_eq!(body["literal"], "{cache_key}-suffix");
    config["providers"]["subq"]["models"][0]["request_params"] = Value::Null;
    assert_eq!(dry(&config)["cache_key"], key);
    assert!(
        send(&config, &["--json"], key)
            .get("prompt_cache_key")
            .is_none()
    );
    config["providers"]["subq"]["models"][0]["request_headers"]["x-route"] = json!("fixed");
    assert_eq!(dry(&config).get("cache_key"), Some(&Value::Null));
    assert!(
        send(&config, &["--json"], "fixed")
            .get("prompt_cache_key")
            .is_none()
    );
}

#[test]
fn cache_key_ignores_question_and_reasoning_effort_is_forwarded() {
    let (a, _) = request(
        &["--model", "p", "first question"],
        "same input",
        Value::Null,
    );
    let (b, _) = request(
        &["--model", "p", "second question"],
        "same input",
        Value::Null,
    );
    assert_eq!(a["model"], "example");
    assert_eq!(a["max_tokens"], 512);
    assert_eq!(a["temperature"], 0.25);
    assert_eq!(a["label"], "a&b");
    assert_eq!(a["flag"], true);
    assert_eq!(a["fixed"], "literal");
    assert_eq!(a["custom_key"].as_str().unwrap().len(), 64);
    let (other, _) = request(&["-m", "p", "q"], "different", Value::Null);
    assert_ne!(other["custom_key"], a["custom_key"]);
    assert_eq!(a["custom_key"], b["custom_key"]);
    assert_eq!(a["second_key"], a["custom_key"]);
    assert_eq!(a["reasoning_effort"], "low");
    let (c, _) = request(
        &["--model", "plain", "first question"],
        "same input",
        Value::Null,
    );
    assert_eq!(c["reasoning_effort"], "medium");
}

#[test]
fn json_preserves_text_and_reports_final_usage() {
    let events = [
        json!({"choices":[{"index":0,"delta":{"content":" \"hello\"\n"}}]}),
        json!({"choices":[{"index":0,"delta":{"content":"🌍\\ "},"finish_reason":"stop"}]}),
        json!({"model":"example", "choices":[], "usage":{"prompt_tokens":12, "completion_tokens":2,
            "total_tokens":14, "prompt_tokens_details":{"cached_tokens":0}}}),
    ];
    let mut cmd = ciro();
    cmd.args(["--json", "-m", "p", "Review the code."]);
    let (body, output) = exchange(&mut cmd, "private context", &events);
    assert_eq!(body["stream"], true);
    assert_eq!(body["messages"][0]["content"], "");
    let report = json_report(&output);
    assert!(output.stderr.is_empty(), "{output:?}");
    let duration = report["duration_ms"].as_u64().unwrap();
    let expected = json!({
        "type": "response", "alias": "p",
        "provider": "local", "model": "example",
        "text": " \"hello\"\n🌍\\ ", "duration_ms": duration,
        "usage": {"input_tokens": 12, "output_tokens": 2, "total_tokens": 14,
            "cache_read_input_tokens": 0, "cache_write_input_tokens": null}
    });
    assert_eq!(report, expected);
}

#[test]
fn json_omits_prompts_and_preserves_missing_usage_as_null() {
    let events = [json!({"choices":[{"index":0,"delta":{"content":"OK"},"finish_reason":"stop"}]})];
    let mut cmd = ciro();
    cmd.args(["--json", "question"]);
    let output = exchange(&mut cmd, "", &events).1;
    let report = json_report(&output);
    assert_eq!(report["alias"], "plain");
    assert!(report.get("prompt").is_none());
    assert_eq!(report["text"], "OK");
    let usage = report["usage"].as_object().unwrap();
    assert!(usage.values().all(Value::is_null));
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn json_stream_errors_use_codes_and_publish_no_partial_output() {
    let interrupted = json!({"error":{"message":"interrupted"}});
    let length = json!({"choices":[{"index":0,"delta":{},"finish_reason":"length"}]});
    let stop = json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]});
    for (text, last, code, expected) in [
        ("partial", interrupted, "stream_failed", "stream provider"),
        (
            "partial",
            length,
            "output_limit_reached",
            "output token limit",
        ),
        (" \n", stop, "empty_response", "no text"),
    ] {
        let events = [
            json!({"choices":[{"index":0,"delta":{"content":text}}]}),
            json!({"model":"example","choices":[],"usage":{"prompt_tokens":12,"completion_tokens":1,
                "total_tokens":13,"prompt_tokens_details":{"cached_tokens":8}}}),
            json!({"model":"example","choices":[],"usage":{"prompt_tokens":12,"completion_tokens":2,
                "total_tokens":14}}),
            last,
        ];
        let mut cmd = ciro();
        cmd.args(["--json", "question"]);
        let error = assert_json_error(&exchange(&mut cmd, SECRET, &events).1, code, expected);
        assert_eq!(
            error["usage"],
            json!({"input_tokens":12,"output_tokens":2,"total_tokens":14,
            "cache_read_input_tokens":8,"cache_write_input_tokens":null})
        );
        assert!(!error.to_string().contains(SECRET));
    }
}

#[test]
fn request_failure_names_the_provider_in_plain_and_json_errors() {
    let response = || {
        Response::from_string(r#"{"error":{"message":"too much context"}}"#).with_status_code(413)
    };
    let ask = |args: &[&str]| exchange_response(ciro().args(args), "", response()).1;
    let output = ask(&["question"]);
    assert!(!output.status.success() && output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.starts_with("error: "), "{stderr}");
    assert!(
        stderr.contains("failed to start request to provider 'local'"),
        "{stderr}"
    );
    assert!(stderr.contains("too much context"), "{stderr}");
    let output = ask(&["--json", "question"]);
    let error = assert_json_error(&output, "request_failed", "failed to start request");
    assert!(
        error["usage"]
            .as_object()
            .unwrap()
            .values()
            .all(Value::is_null)
    );
    let message = error["message"].as_str().unwrap();
    assert!(message.contains("too much context"));
}

#[test]
fn broken_output_preserves_available_stats() {
    let schema = schema_file("broken-output", &answer_schema().to_string());
    let events = [
        json!({"model":"example","choices":[],"usage":{"prompt_tokens":12,"completion_tokens":2}}),
        json!({"choices":[{"index":0,"delta":{"content":r#"{"answer":"ok"}"#},"finish_reason":"stop"}]}),
    ];
    for args in [
        &["--json"][..],
        &["--stats"],
        &["--stats", "--schema", schema.to_str().unwrap()],
    ] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let mut cmd = ciro();
        cmd.args(args).arg("question").stdout(writer);
        let output = exchange(&mut cmd, "", &events).1;
        if args[0] == "--json" {
            let error = assert_json_error(&output, "output_failed", "deliver response");
            assert_eq!(error["usage"]["input_tokens"], 12);
        } else {
            assert!(!output.status.success());
            assert!(String::from_utf8_lossy(&output.stderr).contains("Input: 12"));
        }
    }
}

#[test]
fn plain_stream_failure_preserves_partial_output() {
    let events = [
        json!({"choices":[{"index":0,"delta":{"content":"partial"}}]}),
        json!({"error":{"message":"stream interrupted"}}),
    ];
    let output = exchange(ciro().args(["question"]), "", &events).1;
    assert!(!output.status.success());
    assert_eq!(output.stdout, b"partial");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("failed to stream provider response"));
    assert!(stderr.contains("stream interrupted"), "{stderr}");
}

#[test]
fn whitespace_is_streamed_but_is_not_an_answer() {
    for (answer, success) in [("", false), ("ok", true)] {
        let events = [
            json!({"choices":[{"index":0,"delta":{"content":" "}}]}),
            json!({"choices":[{"index":0,"delta":{"content":answer}}]}),
            json!({"choices":[{"index":0,"delta":{"content":"\n"},"finish_reason":"stop"}]}),
        ];
        let output = exchange(ciro().args(["question"]), "", &events).1;
        assert_eq!(output.status.success(), success, "{output:?}");
        assert_eq!(output.stdout, format!(" {answer}\n").as_bytes());
        if !success {
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(stderr.contains("provider returned no text"));
        }
    }
}

#[test]
fn empty_and_truncated_streams_fail_but_report_usage() {
    for (reason, error) in [
        ("stop", "provider returned no text"),
        ("length", "output token limit"),
    ] {
        let events = [
            json!({"model":"example", "choices":[{"index":0,"delta":{},"finish_reason":reason}]}),
            json!({"choices":[], "usage":{"prompt_tokens":12, "completion_tokens":10,
                "prompt_tokens_details":{"cached_tokens":0}}}),
        ];
        let mut cmd = ciro();
        cmd.args(["--stats", "-m", "p", "question"]);
        let output = exchange(&mut cmd, "", &events).1;
        assert!(!output.status.success() && output.stdout.is_empty());
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.starts_with("Input: 12  Cached: 0 (0.0%)"));
        assert!(stderr.contains(error), "{stderr}");
    }
}

#[cfg(unix)]
#[test]
fn terminal_skips_stdin_and_separates_stats_from_answer() {
    use std::io::{BufRead, BufReader};
    for (redirect, answer) in [(false, "OK"), (false, "OK\n"), (true, "OK")] {
        let events =
            [json!({"choices":[{"index":0,"delta":{"content":answer},"finish_reason":"stop"}]})];
        let tty = nix::pty::openpty(None, None).unwrap();
        let stdout = if redirect {
            Stdio::piped()
        } else {
            tty.slave.try_clone().unwrap().into()
        };
        let mut cmd = ciro();
        cmd.args(["--stats", "question"])
            .stdin(tty.slave.try_clone().unwrap())
            .stdout(stdout)
            .stderr(tty.slave);
        let (_, output) = exchange(&mut cmd, "", &events);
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
fn zero_or_inconsistent_input_has_no_cache_percentage_and_unknown_stats_are_na() {
    for (input, cached) in [(0, 0), (3, 5)] {
        let usage = json!({"prompt_tokens":input, "completion_tokens":1,
            "prompt_tokens_details":{"cached_tokens":cached}});
        let (body, stats) = request(&["--stats", "question"], "  ", usage);
        assert_eq!(body["model"], "example");
        assert_eq!(body["messages"][1]["content"], "question");
        let prefix = format!("Input: {input}  Cached: {cached}  Output: 1");
        assert!(stats.starts_with(&prefix), "{stats}");
    }
    let (_, stats) = request(&["--stats", "question"], "", Value::Null);
    assert!(stats.starts_with("Input: n/a  Cached: n/a  Output: n/a"));
}

#[test]
fn schema_is_forwarded_recursively_only_when_requested() {
    let schema = answer_schema();
    let path = schema_file("schema-forward", &schema.to_string());
    let path = path.to_str().unwrap();
    let events = [
        json!({"choices":[{"index":0,"delta":{"content":r#"{"answer":"#}}]}),
        json!({"choices":[{"index":0,"delta":{"content":r#""ok"}"#},"finish_reason":"stop"}]}),
    ];

    let mut cmd = ciro();
    cmd.args(["--schema", path, "question"]);
    let (body, output) = exchange(&mut cmd, "", &events);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, br#"{"answer":"ok"}"#);
    assert_eq!(body["response_format"]["json_schema"]["schema"], schema);
    assert_eq!(body["fixed"], "literal");
    assert_eq!(body["response_format"]["json_schema"]["nested"][0], schema);
    assert_eq!(
        body["response_format"]["json_schema"]["nested"][1]["literal"],
        schema
    );

    let (normal, _) = request(&["question"], "", Value::Null);
    assert!(normal.get("response_format").is_none());
}

#[test]
fn schema_json_mode_keeps_the_answer_as_text() {
    let schema = answer_schema();
    let path = schema_file("schema-json-output", &schema.to_string());
    let path = path.to_str().unwrap();
    let events = [
        json!({"choices":[{"index":0,"delta":{"content":r#"{"answer":"ok"}"#},"finish_reason":"stop"}]}),
    ];
    let mut cmd = ciro();
    cmd.args(["--json", "--schema", path, "question"]);
    let (body, output) = exchange(&mut cmd, "", &events);
    let report = json_report(&output);
    assert_eq!(report["text"], r#"{"answer":"ok"}"#);
    assert_eq!(body["response_format"]["json_schema"]["schema"], schema);
}

#[test]
fn schema_rejects_invalid_json_and_schema_mismatches_without_output() {
    let path = schema_file("schema-invalid-response", &answer_schema().to_string());
    let path = path.to_str().unwrap();
    for text in ["not json", r#"{"other":1}"#] {
        let events = [
            json!({"choices":[{"index":0,"delta":{"content":text},"finish_reason":"stop"}]}),
            json!({"model":"example","choices":[],"usage":{"prompt_tokens":30,"completion_tokens":4,
                "prompt_tokens_details":{"cached_tokens":20}}}),
        ];
        let mut cmd = ciro();
        cmd.args(["--json", "--schema", path, "question"]);
        let (_, output) = exchange(&mut cmd, "", &events);
        let error = assert_json_error(&output, "invalid_response", "schema");
        assert_eq!(error["usage"]["cache_read_input_tokens"], 20);
        assert_eq!(error["usage"]["output_tokens"], 4);
    }
}

#[test]
fn schema_truncation_does_not_publish_partial_stdout() {
    let path = schema_file("schema-truncated", &answer_schema().to_string());
    let path = path.to_str().unwrap();
    let events = [
        json!({"choices":[{"index":0,"delta":{"content":"partial"}}]}),
        json!({"choices":[{"index":0,"delta":{},"finish_reason":"length"}]}),
    ];
    let mut cmd = ciro();
    cmd.args(["--schema", path, "question"]);
    let (_, output) = exchange(&mut cmd, "", &events);
    assert!(!output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("output token limit"),
        "{output:?}"
    );
}

#[test]
fn schema_dry_run_is_offline_and_schema_configuration_is_validated() {
    let missing = temp_root("schema-missing").join("missing.json");
    json_error(
        &[
            "--json",
            "--dry",
            "--schema",
            missing.to_str().unwrap(),
            "question",
        ],
        EXAMPLE,
        "io_error",
        "missing.json",
    );
    let path = schema_file("schema-dry", &answer_schema().to_string());
    let path = path.to_str().unwrap();
    let report = json_ok(&["--json", "--dry", "--schema", path, "question"], EXAMPLE);
    assert_eq!(report["type"], "dry");
    let plain = json_ok(&["--json", "--dry", "question"], EXAMPLE);
    assert!(
        report["estimate"]["input_tokens"].as_u64().unwrap()
            > plain["estimate"]["input_tokens"].as_u64().unwrap()
    );

    let mut overridden = example_json();
    overridden["providers"]["subq"]["schema_request_params"]["prompt_cache_key"] = json!("fixed");
    let report = json_ok(
        &["--json", "--dry", "--schema", path, "question"],
        &overridden.to_string(),
    );
    assert_eq!(report["cache_key"], Value::Null);

    let invalid_json = schema_file("schema-invalid-file", "{not json");
    json_error(
        &[
            "--json",
            "--dry",
            "--schema",
            invalid_json.to_str().unwrap(),
            "question",
        ],
        EXAMPLE,
        "invalid_schema",
        "schema",
    );
    let invalid_schema = schema_file(
        "schema-invalid-syntax",
        r#"{"type":"not-a-json-schema-type"}"#,
    );
    json_error(
        &[
            "--json",
            "--dry",
            "--schema",
            invalid_schema.to_str().unwrap(),
            "question",
        ],
        EXAMPLE,
        "invalid_schema",
        "schema",
    );

    let mut config = example_json();
    config["providers"]["subq"]["schema_request_params"] = json!({"format": "literal"});
    json_error(
        &["--json", "--dry", "--schema", path, "question"],
        &config.to_string(),
        "invalid_config",
        "{schema}",
    );

    config["providers"]["subq"]["schema_request_params"] = json!({"max_tokens": 10});
    json_error(
        &["--json", "--dry", "--schema", path, "question"],
        &config.to_string(),
        "invalid_config",
        "max_tokens",
    );
}

#[test]
fn schema_reports_unsupported_provider() {
    let schema = schema_file("schema-unsupported", &answer_schema().to_string());
    let schema = schema.to_str().unwrap();
    let mut config = example_json();
    config["providers"]["subq"]
        .as_object_mut()
        .unwrap()
        .remove("schema_request_params");
    json_error(
        &["--json", "--schema", schema, "question"],
        &config.to_string(),
        "schema_unsupported",
        "provider",
    );
}
