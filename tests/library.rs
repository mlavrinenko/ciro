use ciro::report::ErrorCode;
use ciro::{Config, Error};

#[test]
fn named_prompts_override_the_profile_without_mutating_later_requests() -> anyhow::Result<()> {
    let config = Config::parse(
        r#"
providers:
  local: {name: local, engine: ollama, display_name: Local, base_url: 'http://localhost:11434'}
profiles:
  local: {provider: local, model: example, system: 'hello'}
prompts:
  long: 'hello world'
"#,
    )?;
    let prepare = |prompt| config.prepare("local", prompt, "code".into(), "");
    let named = prepare(Some("long"))?;
    let default = prepare(None)?;
    assert_eq!(named.selection().prompt, Some("long"));
    assert_eq!(default.selection().prompt, None);
    assert_eq!(
        named.estimate()?.input_tokens,
        default.estimate()?.input_tokens + 1
    );
    Ok(())
}

#[test]
fn local_failures_are_distinct_from_provider_failures() {
    let estimate = Error::Estimate(anyhow::anyhow!("token count overflow"));
    let output = Error::Output(std::io::Error::from(std::io::ErrorKind::BrokenPipe).into());
    assert_eq!(ErrorCode::from(&estimate), ErrorCode::EstimateFailed);
    assert_eq!(ErrorCode::from(&output), ErrorCode::OutputFailed);
}
