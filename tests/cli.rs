use std::io::Write;
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration;

use serde_json::{Value, json};
use tiny_http::{Header, Response, Server};

const SECRET: &str = "sk-ciro-secret-value-123";
const EXAMPLE: &str = include_str!("../examples/subq.yaml");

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

fn run_with_credentials(args: &[&str], config: &str) -> Output {
    ciro()
        .env("CIRO_CONFIG", config)
        .env("SUBQ_API_KEY", SECRET)
        .args(args)
        .output()
        .unwrap()
}

fn example_json() -> Value {
    serde_saphyr::from_str(EXAMPLE).unwrap()
}

fn no_limits() -> String {
    EXAMPLE
        .replace("    limits: *limits", "")
        .replace("      max_tokens: 1024", "")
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
        "providers": {"local": {"name": "local", "display_name": "Test",
            "engine": "openai_compatible", "base_url": base_url,
            "requires_auth": false, "timeout_seconds": 5, "future_field": true}},
        "profiles": {
            "plain": {"provider": "local", "model": "example"},
            "p": {"provider": "local", "model": {"model_name": "example", "max_tokens": 512, "future_field": true,
                "request_params": {"custom_key": "{cache_key}", "second_key": "{cache_key}",
                    "fixed": "literal"}}}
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
fn config_path_needs_no_config() {
    let root = std::env::current_dir().unwrap().join("missing-config-dir");
    let isolated = || {
        let mut cmd = ciro();
        cmd.env("HOME", &root).env("XDG_CONFIG_HOME", &root);
        cmd
    };
    let output = isolated()
        .env("CIRO_CONFIG", "invalid")
        .args(["config", "path"])
        .output()
        .unwrap();
    assert!(output.status.success() && output.stderr.is_empty());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let path = std::path::Path::new(stdout.trim_end());
    assert!(path.is_absolute() && path.ends_with("ciro/config.yaml"));
    #[cfg(target_os = "linux")]
    assert_eq!(path, root.join("ciro/config.yaml"));
    let output = isolated()
        .env("CIRO_CONFIG", "invalid")
        .args(["--json", "config", "path"])
        .output()
        .unwrap();
    let expected = json!({"type": "config_path", "path": path.to_str().unwrap()});
    assert_eq!(json_report(&output), expected);
    assert!(output.stderr.is_empty(), "{output:?}");
    #[cfg(unix)]
    {
        let output = isolated().args(["config", "check"]).output().unwrap();
        assert!(!output.status.success() && output.stdout.is_empty());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(path.to_str().unwrap()));
        assert!(stderr.contains("--config PATH"));
    }
}

#[cfg(unix)]
#[test]
fn non_utf8_config_is_not_treated_as_missing() {
    use std::os::unix::ffi::OsStrExt;
    let mut cmd = ciro();
    cmd.env("CIRO_CONFIG", std::ffi::OsStr::from_bytes(b"\xff"))
        .args(["config", "check"]);
    let output = cmd.output().unwrap();
    assert!(!output.status.success() && output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(stderr, "error: CIRO_CONFIG is not valid UTF-8\n");
}

#[test]
fn dry_always_prints_human_report_and_needs_no_credentials() {
    let text = normalize_whitespace(&plain_ok(&["dry", "brief", "hello world"], EXAMPLE));
    assert!(text.contains("Profile brief"));
    assert!(text.contains("Provider subq"));
    assert!(text.contains("Model subq-savant-1.5"));
    assert!(text.contains("Estimated input 2"));
    assert!(text.contains("Budgeted input 3 (15% margin)"));
    assert!(text.contains("Input limit 3,872,000"));
    assert!(text.contains("Output cap 1,024"));
    assert!(text.contains("Context 1,027 / 4,194,304 (0.0%), 4,193,277 tokens remaining"));
    assert!(!text.contains("Prompt"));
    let yaml = EXAMPLE.replace("4194304", "128004");
    let text = plain_ok(&["dry", "savant", "hello world"], &yaml);
    assert!(text.contains("1 token remaining"));
    let config = no_limits();
    let text = normalize_whitespace(&plain_ok(&["dry", "brief", "hello"], &config));
    assert!(text.contains("Estimated input 1"));
    assert!(text.contains("Output cap not set (no tokens reserved)"));
    assert!(!text.contains("Budgeted input") && !text.contains("Context"));
}

#[test]
fn dry_prints_report_before_failing_over_budget_checks() {
    let yaml = EXAMPLE.replace("context: 4194304", "context: 128001");
    let output = run(&["dry", "savant", "hello world"], &yaml);
    assert!(!output.status.success(), "{output:?}");
    let text = normalize_whitespace(&String::from_utf8(output.stdout).unwrap());
    assert!(text.contains("Output cap 128,000"));
    assert!(text.contains("Context 128,003 / 128,001 (100.0%), 2 tokens over"));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("exceeds context window 128001"), "{stderr}");
    let yaml = EXAMPLE.replace("input: 3872000", "input: 1");
    let output = run(&["dry", "brief", "hello world"], &yaml);
    assert!(!output.status.success(), "{output:?}");
    let text = normalize_whitespace(&String::from_utf8(output.stdout).unwrap());
    assert!(text.contains("Estimated input 2"));
    assert!(text.contains("Budgeted input 3 (15% margin)"));
    assert!(text.contains("Output cap 1,024"));
    assert!(text.contains("4,193,277 tokens remaining"));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("exceeds input limit 1"), "{stderr}");
    let args = ["--json", "dry", "brief", "hello world"];
    json_error(&args, &yaml, "input_limit_exceeded", "input limit 1");
}

#[test]
fn dry_json_reports_estimates_without_credentials() {
    let report = json_ok(&["--json", "dry", "brief", "hello world"], EXAMPLE);
    let expected = json!({"type": "dry", "profile": "brief", "prompt": null,
        "provider": "subq", "model": "subq-savant-1.5",
        "estimate": {"input_tokens": 2, "budgeted_input_tokens": 3, "max_tokens": 1024,
            "limits": {"context": 4194304, "input": 3872000, "output": 128000, "margin_percent": 15}}});
    assert_eq!(report, expected);
    let config = no_limits();
    let report = json_ok(&["dry", "brief", "hello", "--json"], &config);
    let expected = json!({"type": "dry", "profile": "brief", "prompt": null,
        "provider": "subq", "model": "subq-savant-1.5",
        "estimate": {"input_tokens": 1, "budgeted_input_tokens": 1, "max_tokens": null,
            "limits": {"context": null, "input": null, "output": null, "margin_percent": 0}}});
    assert_eq!(report, expected);
}

#[test]
fn dry_counts_prompt_and_reads_question_file_without_limits() {
    let config = no_limits();
    let args = ["--json", "dry", "brief", "--prompt", "review", "hello"];
    let output = run_stdin(&args, &config, "code");
    let report = json_report(&output);
    let tokenizer = bpe_openai::o200k_base();
    let prompt = "Review the supplied code for correctness and maintainability.\nCite the file and function for each finding. Prioritize concrete bugs.\n";
    let count = tokenizer.count(prompt) + tokenizer.count("<context>\ncode\n</context>\n\nhello");
    assert_eq!(report["prompt"], "review");
    assert_eq!(report["estimate"]["input_tokens"], json!(count));
    assert_eq!(report["estimate"]["budgeted_input_tokens"], json!(count));
    assert_eq!(report["estimate"]["max_tokens"], Value::Null);
    assert!(output.stderr.is_empty(), "{output:?}");
    let source = std::fs::read_to_string("src/main.rs").unwrap();
    let count = bpe_openai::o200k_base().count(source.trim_end());
    let report = json_ok(&["--json", "dry", "brief", "-f", "src/main.rs"], &config);
    assert_eq!(report["prompt"], Value::Null);
    assert_eq!(report["estimate"]["input_tokens"], json!(count));
    assert_eq!(report["estimate"]["max_tokens"], Value::Null);
}

#[test]
fn omitting_question_requires_system_prompt_and_context() {
    for (args, context, success) in [
        (&["dry", "savant"][..], "code", false),
        (&["dry", "savant", "-p", "review"][..], " \n", false),
        (&["dry", "savant", "-p", "review"][..], "code", true),
    ] {
        let output = run_stdin(args, EXAMPLE, context);
        assert_eq!(output.status.success(), success, "{output:?}");
        if success {
            assert!(output.stderr.is_empty(), "{output:?}");
            let text = normalize_whitespace(&String::from_utf8(output.stdout).unwrap());
            assert!(text.contains("Prompt review"));
            assert!(text.contains("Estimated input"));
        } else {
            assert!(output.stdout.is_empty(), "{output:?}");
            let stderr = String::from_utf8(output.stderr).unwrap();
            assert!(stderr.starts_with("error: provide a question"));
            assert!(stderr.contains("--question-file"));
            assert!(stderr.ends_with("or pipe context on stdin with a system prompt\n"));
        }
    }
}

#[test]
fn json_error_codes_match_failures() {
    for (args, code, expected) in [
        (
            &["--json", "ask", "missing", "q"][..],
            "unknown_profile",
            "missing'. See `ciro list profiles`.",
        ),
        (
            &["--json", "ask", "savant", "-p", "missing", "q"][..],
            "unknown_prompt",
            "missing'. See `ciro list prompts`.",
        ),
        (
            &["--json", "ask", "savant"][..],
            "missing_question",
            "--question-file",
        ),
        (
            &["--json", "ask", "savant", "-f", "missing.txt"][..],
            "io_error",
            "missing.txt",
        ),
        (
            &["--json", "ask", "savant", "q"][..],
            "provider_unavailable",
            "provider 'subq'",
        ),
    ] {
        json_error(args, EXAMPLE, code, expected);
    }
    let args = ["--json", "config", "check"];
    json_error(
        &args,
        "{providers: {}, profiles: {}}",
        "invalid_config",
        "no profiles",
    );
}

#[test]
fn invalid_selections_fail_before_reading_input() {
    fails(
        &["ask", "missing", "-f", "missing.txt"],
        EXAMPLE,
        "unknown profile",
    );
    fails(
        &["dry", "savant", "-p", "missing", "-f", "missing.txt"],
        EXAMPLE,
        "unknown prompt",
    );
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
        let args = ["ask", "savant", "This is longer than one token"];
        let stderr = plain_err(&args, &yaml);
        assert!(stderr.contains(expected), "{stderr:?}");
        assert!(!stderr.contains("failed to load provider"), "{stderr:?}");
        let args = ["--json", "ask", "savant", "This is longer than one token"];
        json_error(&args, &yaml, code, expected);
    }
}

#[test]
fn config_check_reports_confirmation_and_validates_all_sources() {
    let valid = "Configuration is valid.\n";
    assert_eq!(plain_ok(&["config", "check"], EXAMPLE), valid);
    let expected = json!({"type": "config_check", "valid": true});
    assert_eq!(json_ok(&["--json", "config", "check"], EXAMPLE), expected);
    let mut templated = example_json();
    templated["providers"]["subq"]["base_url"] = json!("${CIRO_TEST_HOST}/v1");
    templated["providers"]["subq"]["env_vars"] =
        json!([{"name": "CIRO_TEST_HOST", "required": true}]);
    assert_eq!(
        plain_ok(&["config", "check"], &templated.to_string()),
        valid
    );
    for (from, to, expected) in [
        ("provider: subq", "provider: unknown", "unknown provider"),
        ("engine: openai", "engine: nonexistent", "invalid provider"),
        ("engine: openai", "", "providers.subq"),
        ("https://api.subq.ai/v1", "not-a-url", "invalid base_url"),
        ("https://api.subq.ai/v1", "file:///tmp", "HTTP or HTTPS"),
        ("https://api.subq.ai/v1", "${HOST}/v1", "invalid base_url"),
        ("  subq:", "  '':", "invalid provider name"),
        ("brief:", "' brief':", "invalid profile name"),
        ("review:", "'code review':", "invalid prompt name"),
        ("max_tokens: 1024", "max_tokens: nope", "invalid type"),
        ("provider: subq", "typo: subq", "typo"),
        ("model_name: *savant", "typo: *savant", "model_name"),
        ("model_name: *savant", "model_name: ' '", "empty model"),
        ("input: 3872000", "input: 0", "must be positive"),
        ("max_tokens: 1024", "max_tokens: 0", "must be positive"),
        (
            "max_tokens: 1024",
            "max_tokens: 128001",
            "exceeds output limit",
        ),
        ("context: 4194304", "context: 128000", "leave input space"),
    ] {
        let yaml = EXAMPLE.replace(from, to);
        assert_ne!(yaml, EXAMPLE, "mutation {from:?} did not apply");
        fails(&["config", "check"], &yaml, expected);
    }
    for (yaml, expected) in [
        ("{providers: {}, profiles: {}}", "no profiles configured"),
        (
            "{providers: {}, profiles: {p: {provider: x, model: 1}}}",
            "invalid type",
        ),
    ] {
        fails(&["config", "check"], yaml, expected);
    }
    for file in ["nonexistent.yaml", "Cargo.toml"] {
        fails(&["--config", file, "config", "check"], EXAMPLE, file);
    }
    let mut config = example_json();
    let mut other = config["providers"]["subq"].clone();
    other["auth"] = json!({"command": "unused"});
    config["providers"]["other"] = other;
    fails(
        &["config", "check"],
        &config.to_string(),
        "invalid provider 'other'",
    );
}

#[test]
fn config_errors_do_not_quote_nearby_credentials() {
    let config = json!({
        "providers": {"bad": {"headers": {"Authorization": format!("Bearer {SECRET}")}}},
        "profiles": {}
    })
    .to_string();
    let error = json_error(
        &["--json", "config", "check"],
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
        config["profiles"]["brief"]["model"]["request_params"] = params;
        fails(
            &["config", "check"],
            &config.to_string(),
            "profile 'brief': use model.max_tokens",
        );
    }
}

#[test]
fn providers_cannot_set_models_or_dynamic_models() {
    for (field, value) in [
        ("models", json!([])),
        ("models", json!([{"name": "m"}])),
        ("dynamic_models", json!(false)),
        ("dynamic_models", json!(true)),
    ] {
        let mut config = example_json();
        let provider = config["providers"]["subq"].as_object_mut().unwrap();
        provider.insert(field.to_owned(), value);
        let yaml = config.to_string();
        fails(&["config", "check"], &yaml, field);
        let args = ["--json", "config", "check"];
        json_error(&args, &yaml, "invalid_config", field);
    }
}

#[test]
fn at_signs_are_allowed_in_provider_profile_and_prompt_names() {
    let mut config = example_json();
    let providers = config["providers"].as_object_mut().unwrap();
    let mut provider = providers.remove("subq").unwrap();
    provider["name"] = json!("sub@q");
    providers.insert("sub@q".to_owned(), provider);
    let profiles = config["profiles"].as_object_mut().unwrap();
    for profile in profiles.values_mut() {
        profile["provider"] = json!("sub@q");
    }
    let brief = profiles.remove("brief").unwrap();
    profiles.insert("@brief".to_owned(), brief);
    let prompts = config["prompts"].as_object_mut().unwrap();
    let review = prompts.remove("review").unwrap();
    prompts.insert("review@".to_owned(), review);
    let yaml = config.to_string();
    let report = json_ok(
        &["--json", "dry", "@brief", "-p", "review@", "hello"],
        &yaml,
    );
    assert_eq!(report["profile"], "@brief");
    assert_eq!(report["prompt"], "review@");
    assert_eq!(report["provider"], "sub@q");
    assert_eq!(report["model"], "subq-savant-1.5");
}

#[test]
fn list_json_reports_resources_without_secrets() {
    let output = run_with_credentials(&["--json", "list", "profiles"], EXAMPLE);
    let report = json_report(&output);
    let expected = json!({"type": "profiles", "profiles": [
        {"name": "brief", "provider": "subq", "model": "subq-savant-1.5", "max_tokens": 1024},
        {"name": "savant", "provider": "subq", "model": "subq-savant-1.5", "max_tokens": 128000}
    ]});
    assert_eq!(report, expected);
    let mut config = example_json();
    config["providers"]["subq"]["headers"] = json!({"Authorization": format!("Bearer {SECRET}")});
    let output = run_with_credentials(&["--json", "list", "providers"], &config.to_string());
    assert!(output.stderr.is_empty(), "{output:?}");
    let expected = json!({"type": "providers",
        "providers": [{"name": "subq", "engine": "openai", "display_name": "SubQ"}]});
    assert_eq!(json_report(&output), expected);
    assert!(!String::from_utf8_lossy(&output.stdout).contains(SECRET));
    let expected = json!({"type": "prompts", "prompts": [{"name": "review",
        "description": "Review the supplied code for correctness and maintainability."}]});
    assert_eq!(json_ok(&["--json", "list", "prompts"], EXAMPLE), expected);
}

#[test]
fn list_plain_profiles_not_set_and_prompt_edges() {
    let config = no_limits();
    let text = normalize_whitespace(&plain_ok(&["list", "profiles"], &config));
    assert!(text.contains("brief subq subq-savant-1.5 not set"));
    let output = run_with_credentials(&["list", "providers"], EXAMPLE);
    assert!(output.status.success() && output.stderr.is_empty());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(!stdout.contains(SECRET), "{stdout:?}");
    assert!(normalize_whitespace(&stdout).contains("subq openai SubQ"));
    let mut config = example_json();
    config["prompts"] =
        json!({"multi": "\n \nFirst real line\nSecond line\n", "single": "Only line\n"});
    let text = normalize_whitespace(&plain_ok(&["list", "prompts"], &config.to_string()));
    assert!(text.contains("multi First real line"));
    assert!(!text.contains("Second line"));
    let report = json_ok(&["--json", "list", "prompts"], &config.to_string());
    let prompts = report["prompts"].as_array().unwrap();
    assert_eq!(prompts[0]["description"], "First real line");
    assert_eq!(prompts[1]["description"], "Only line");
    config.as_object_mut().unwrap().remove("prompts");
    let yaml = config.to_string();
    let expected = json!({"type": "prompts", "prompts": []});
    assert_eq!(json_ok(&["--json", "list", "prompts"], &yaml), expected);
    let plain = plain_ok(&["list", "prompts"], &yaml);
    assert_eq!(plain, "No named prompts configured.\n");
}

#[test]
fn shell_completion_uses_the_cli_grammar_without_credentials() {
    let output = ciro()
        .env("CIRO_COMPLETE", "bash")
        .env("_CLAP_COMPLETE_INDEX", "2")
        .env("_CLAP_IFS", "\n")
        .args(["--", "ciro", "list", "p"])
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    let candidates = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        candidates.lines().collect::<Vec<_>>(),
        ["profiles", "prompts", "providers"]
    );
}

#[test]
fn global_flags_work_before_and_after_subcommands() {
    for args in [
        &["--json", "dry", "brief", "hello"][..],
        &["dry", "--json", "brief", "hello"][..],
        &["dry", "brief", "--json", "hello"][..],
        &["dry", "brief", "hello", "--json"][..],
    ] {
        let report = json_ok(args, EXAMPLE);
        assert_eq!(report["type"], "dry");
        assert_eq!(report["profile"], "brief");
        assert_eq!(report["prompt"], Value::Null);
    }
    for args in [
        &["-c", "examples/subq.yaml", "config", "check"][..],
        &["--config", "examples/subq.yaml", "config", "check"][..],
        &["config", "check", "-c", "examples/subq.yaml"][..],
        &["config", "check", "--config", "examples/subq.yaml"][..],
        &["config", "-c", "examples/subq.yaml", "check"][..],
    ] {
        let out = plain_ok(args, "invalid");
        assert_eq!(out, "Configuration is valid.\n", "{args:?}");
    }
    let expected = json!({"type": "config_check", "valid": true});
    let args = ["--json", "-c", "examples/subq.yaml", "config", "check"];
    assert_eq!(json_ok(&args, "invalid"), expected);
}

#[test]
fn cli_usage_errors_remain_clap_errors() {
    for (args, flag) in [
        (&["--dry", "ask", "savant", "hello"][..], "--dry"),
        (&["--check-config"][..], "--check-config"),
        (&["--config-path"][..], "--config-path"),
    ] {
        clap_err(args, &[flag]);
    }
    let args = ["--json", "ask", "savant", "--prompt-file", "f"];
    clap_err(&args, &["--prompt-file"]);
    for args in [
        &["ask", "p", "question", "--json", "--stats"][..],
        &["ask", "p", "question", "--stats", "--json"][..],
        &["--json", "ask", "p", "question", "--stats"][..],
        &["ask", "--stats", "p", "question", "--json"][..],
    ] {
        let stderr = clap_err(args, &["--stats", "--json"]);
        assert!(!stderr.contains("\"type\""), "{stderr:?}");
    }
    let args = ["ask", "savant", "question", "--question-file", "f"];
    let stderr = clap_err(&args, &["cannot be used", "--question-file"]);
    assert!(!stderr.contains("--prompt-file"), "{stderr:?}");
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
    cmd.args(["--json", "ask", "p", "-p", "review"]);
    let (body, output) = exchange(&mut cmd, "private context", &events);
    assert_eq!(body["stream"], true);
    assert_eq!(body["messages"][0]["content"], "Review the code.");
    let report = json_report(&output);
    assert!(output.stderr.is_empty(), "{output:?}");
    let duration = report["duration_ms"].as_u64().unwrap();
    let expected = json!({
        "type": "response", "profile": "p", "prompt": "review",
        "provider": "local", "model": "example",
        "text": " \"hello\"\n🌍\\ ", "duration_ms": duration,
        "usage": {"input_tokens": 12, "output_tokens": 2, "total_tokens": 14,
            "cache_read_input_tokens": 0, "cache_write_input_tokens": null}
    });
    assert_eq!(report, expected);
}

#[test]
fn json_preserves_missing_prompt_and_usage_as_null() {
    let events = [json!({"choices":[{"index":0,"delta":{"content":"OK"},"finish_reason":"stop"}]})];
    let mut cmd = ciro();
    cmd.args(["ask", "--json", "plain", "question"]);
    let output = exchange(&mut cmd, "", &events).1;
    let report = json_report(&output);
    assert_eq!(report["profile"], "plain");
    assert_eq!(report["prompt"], Value::Null);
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
            last,
        ];
        let mut cmd = ciro();
        cmd.args(["--json", "ask", "plain", "question"]);
        assert_json_error(&exchange(&mut cmd, "", &events).1, code, expected);
    }
}

#[test]
fn request_failure_names_the_provider_in_plain_and_json_errors() {
    let response = || {
        Response::from_string(r#"{"error":{"message":"too much context"}}"#).with_status_code(413)
    };
    let ask = |args: &[&str]| exchange_response(ciro().args(args), "", response()).1;
    let output = ask(&["ask", "plain", "question"]);
    assert!(!output.status.success() && output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.starts_with("error: "), "{stderr}");
    assert!(
        stderr.contains("failed to start request to provider 'local'"),
        "{stderr}"
    );
    assert!(stderr.contains("too much context"), "{stderr}");
    let output = ask(&["--json", "ask", "plain", "question"]);
    let error = assert_json_error(&output, "request_failed", "failed to start request");
    let message = error["message"].as_str().unwrap();
    assert!(message.contains("too much context"));
}

#[test]
fn plain_stream_failure_preserves_partial_output() {
    let events = [
        json!({"choices":[{"index":0,"delta":{"content":"partial"}}]}),
        json!({"error":{"message":"stream interrupted"}}),
    ];
    let output = exchange(ciro().args(["ask", "plain", "question"]), "", &events).1;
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
        let output = exchange(ciro().args(["ask", "plain", "question"]), "", &events).1;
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
        cmd.args(["ask", "--stats", "p", "question"]);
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
        cmd.args(["ask", "--stats", "plain", "question"])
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
        let (body, stats) = request(&["ask", "--stats", "plain", "question"], "  ", usage);
        assert_eq!(body["model"], "example");
        assert_eq!(body["messages"][1]["content"], "question");
        let prefix = format!("Input: {input}  Cached: {cached}  Output: 1");
        assert!(stats.starts_with(&prefix), "{stats}");
    }
    let (_, stats) = request(&["ask", "--stats", "plain", "question"], "", Value::Null);
    assert!(stats.starts_with("Input: n/a  Cached: n/a  Output: n/a"));
}

#[test]
fn stable_prefix_across_processes_and_usage_only_on_stderr() {
    let usage = json!({"prompt_tokens": 10, "completion_tokens": 2, "total_tokens": 12,
        "prompt_tokens_details": {"cached_tokens": 8}});
    let context = "    code 🦀";
    let (a, stats) = request(&["ask", "--stats", "p", "src/main.rs"], context, usage);
    assert!(stats.contains("Input: 10  Cached: 8 (80.0%)  Output: 2"));
    assert_eq!(a["fixed"], "literal");
    assert_eq!(a["max_tokens"], 512);
    let content = "<context>\n    code 🦀\n</context>\n\nsrc/main.rs";
    assert_eq!(a["messages"][1]["content"], content);
    let args = ["ask", "p", "--question-file", "src/main.rs"];
    let (b, stderr) = request(&args, context, Value::Null);
    assert!(stderr.is_empty());
    let content = b["messages"][1]["content"].as_str().unwrap();
    assert!(content.ends_with(include_str!("../src/main.rs").trim_end()));
    assert_eq!(a["custom_key"].as_str().unwrap().len(), 64);
    assert_eq!(a["custom_key"], a["second_key"]);
    assert_eq!(a["custom_key"], b["custom_key"]);
    let (c, stats) = request(
        &["ask", "--stats", "p", "-p", "review"],
        context,
        Value::Null,
    );
    assert!(stats.contains("Cached: n/a"));
    assert_eq!(c["messages"][0]["content"], "Review the code.");
    assert_ne!(a["custom_key"], c["custom_key"]);
    let (d, _) = request(&["ask", "p", "question"], "different code", Value::Null);
    assert_ne!(a["custom_key"], d["custom_key"]);
}
