use ciro::report::ErrorCode;
use ciro::{Config, Error};

#[test]
fn model_override_does_not_change_the_default() -> anyhow::Result<()> {
    let config = Config::parse(
        r#"
default: local/example
aliases:
  short: local/example?max_tokens=10
providers:
  local:
    engine: ollama
    base_url: http://localhost:11434
    models:
      - model_name: example
"#,
    )?;
    let prepare = |alias| config.prepare(alias, "code".into(), "Review this");
    let short = prepare(Some("short"))?;
    let default = prepare(None)?;
    assert_eq!(short.selection().alias, Some("short"));
    assert_eq!(default.selection().alias, None);
    assert_eq!(default.selection().model, "example");
    assert_eq!(short.estimate()?.max_tokens, Some(10));
    assert_eq!(default.estimate()?.max_tokens, None);
    assert!(matches!(
        config.prepare(None, "code".into(), " "),
        Err(Error::MissingQuestion)
    ));
    Ok(())
}

#[test]
fn aliases_must_reference_configured_models_and_respect_limits() {
    for (target, expected) in [
        ("other/model", "unknown model"),
        ("other", "requires provider/model"),
        (
            "subq/subq-savant-1.5?max_tokens=128001",
            "exceeds output limit",
        ),
        ("subq/subq-savant-1.5?max_output_tokens=1", "use max_tokens"),
        ("subq/subq-savant-1.5?model=other", "cannot override"),
        ("subq/subq-savant-1.5?a=1&a=2", "duplicate parameter"),
        ("subq/subq-savant-1.5?bad", "expected key=value"),
    ] {
        let text = format!(
            "{}\naliases:\n  custom: {target}\n",
            include_str!("../res/config.yaml")
        );
        let error = Config::parse(&text).err().unwrap();
        assert!(format!("{error:#}").contains(expected), "{error:#}");
    }
}

#[test]
fn local_failures_are_distinct_from_provider_failures() {
    let estimate = Error::Estimate(anyhow::anyhow!("token count overflow"));
    let output = Error::Output(
        std::io::Error::from(std::io::ErrorKind::BrokenPipe).into(),
        ciro::Stats {
            usage: ciro::Usage::default(),
            elapsed: std::time::Duration::ZERO,
        },
    );
    assert_eq!(ErrorCode::from(&estimate), ErrorCode::EstimateFailed);
    assert_eq!(ErrorCode::from(&output), ErrorCode::OutputFailed);
}
