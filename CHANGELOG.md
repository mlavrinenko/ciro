# Changelog

## [0.1.0]

- Ask one question with optional, ordered context from files and stdin.
- Create a user config with `ciro --install`, pass a file with `-c`, or set inline `CIRO_CONFIG`.
- Select a provider/model or alias with `--model`, or use the configured default.
- Estimate tokens and check budgets offline with `--dry`. Add `--json` to see the full prompt and cache key.
- Derive `{cache_key}` from the model and context for request parameters and HTTP headers.
- Report elapsed time and available token counts with `--stats` or `--json`, even on request failures.
