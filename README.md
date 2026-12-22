# ciro

Send one question to a language model, with optional context from stdin. Preview token use offline, then change `dry` to `ask` to send the same input.

```sh
git diff | ciro dry savant -p review
git diff | ciro ask savant -p review --stats
```

## Install

- **Cargo:** `cargo install --locked ciro` (Rust 1.95 or newer). From a checkout, use `cargo install --locked --path .`.
- **Binaries:** [GitHub releases](https://github.com/mlavrinenko/ciro/releases) include archives for Linux, macOS and Windows, plus `SHA256SUMS`.
- **Nix:** `nix run github:mlavrinenko/ciro -- --help`

For Bash completion, add `source <(CIRO_COMPLETE=bash ciro)` to `~/.bashrc`.

## First request

Save [the example config](examples/subq.yaml) as `subq.yaml` in your working directory, or use `examples/subq.yaml` from a checkout or release archive. The first three commands need no API key.

```sh
ciro -c subq.yaml config check
ciro -c subq.yaml list profiles
printf 'Hello, world!\n' | ciro -c subq.yaml dry brief 'Translate to Italian.'

# Export SUBQ_API_KEY first. Only ask sends data and may incur charges.
printf 'Hello, world!\n' | ciro -c subq.yaml ask brief 'Translate to Italian.' --stats
```

To omit `-c`, save the config at the path printed by `ciro config path`. Precedence is `-c, --config PATH`, then `CIRO_CONFIG` (inline YAML or JSON, **not** a path), then the default file. Only use trusted configurations: providers can specify endpoints, headers and credential commands.

## Commands

```text
ciro ask    PROFILE [QUESTION | -f PATH] [-p NAME] [--stats]
ciro dry    PROFILE [QUESTION | -f PATH] [-p NAME]
ciro list   profiles | prompts | providers
ciro config path | check
```

- A profile selects a provider, model and optional default system prompt. `-p, --prompt NAME` replaces that prompt. `ciro list prompts` shows the first nonblank line of each named prompt.
- Pass a literal question or use `-f, --question-file PATH` to read a UTF-8 file with trailing whitespace trimmed. Omit the question only with both a system prompt and nonblank piped context.
- ciro reads all piped UTF-8 input into memory and places it before the question. A `request_params` value of `"{cache_key}"` uses a stable digest of the model, system prompt and wrapped context, independent of the question.
- `ask` streams text to stdout. `--stats` prints token usage and duration to stderr. Blank, truncated or interrupted answers fail; streamed text may already have reached stdout.

### Token budgets

`dry` estimates tokens with `o200k_base`; provider counts may differ. `limits.input` applies after adding `margin_percent`. `limits.context` also reserves `model.max_tokens`, which defaults to `limits.output` and cannot exceed it. If both output settings are absent, no output tokens are reserved. Put caps in the profile, not in `request_params`.

`ask` checks the same limits before resolving credentials. An over-budget `dry` still prints the human-readable estimate but exits nonzero.

### Scripts

```bash
set -o pipefail
ciro dry brief 'Summarize this' --json < context.txt | jq '.estimate.budgeted_input_tokens'
ciro ask brief 'Summarize this' --json < context.txt | jq -r '.text'
```

`--json` works with every command and changes ciro's output, not the model's response format. It buffers the complete answer and includes `usage` and `duration_ms`, so it conflicts with `--stats`. Missing counts are `null`.

| Exit | With `--json` |
| --- | --- |
| 0 | One [result object](schemas/output.schema.json) on stdout |
| 1 | Runtime error on stderr with `type: "error"`, a stable `code` and a human-readable `message`; no partial answer |
| 2 | Command-line usage error in plain text on stderr |

### Migrating a pre-release config

Remove `models` and `dynamic_models` from providers. Move model names, YAML anchors and request parameters into profiles as in [the example](examples/subq.yaml), then run `ciro config check`. See the [config schema](schemas/config.schema.json) for editor support. Replace `ciro review@savant` with `ciro ask savant -p review` and `--dry` with the `dry` subcommand.
