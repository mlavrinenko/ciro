# ciro

Context in, response out.

```sh
contasty --strip none --format markdown src/ |
  ciro --stats savant 'Find the funniest comments. Give me exact quotes and file paths.'
```

We asked [SubQ Savant 1.5](https://docs.subq.ai/using-the-api/generate-text/) about 693 files from Linux 2.6.12. Among 3.7 million input tokens, it found this above [`will_become_orphaned_pgrp`](https://github.com/torvalds/linux/blob/v2.6.12/kernel/exit.c#L157):

> “I ask you, have you ever known what it is to be an orphan?”

And above [a macro that writes functions for you](https://github.com/torvalds/linux/blob/v2.6.12/kernel/params.c#L167):

> Lazy bastard, eh?

## Try it

```sh
cargo install --locked --git https://github.com/mlavrinenko/ciro ciro
# After the first crates.io release: cargo install --locked ciro
# or: nix run github:mlavrinenko/ciro -- --help
```

The `mlavrinenko` Cachix cache provides `x86_64-linux` builds from `main`. If Nix already trusts and uses this cache, no additional setup is needed.

Export `SUBQ_API_KEY` and save [the example](examples/subq.yaml) at the path printed by `ciro --config-path`. To override it, set `CIRO_CONFIG` to the [YAML or JSON](schemas/config.schema.json) itself, not a path. `--config PATH` takes precedence over both.

`ciro --check-config` validates all definitions offline. Provider, profile and prompt keys must be nonempty and contain neither whitespace nor `@`. Only a live request resolves the selected provider’s credentials.

```sh
git diff | ciro review@savant
ciro savant -f question.md < context.txt
```

Pass a literal question or use `-f PATH` to read one from a UTF-8 file (trailing whitespace is trimmed). You can omit the question only when you pipe nonblank context and supply a system prompt, either in the profile or with `PROMPT@PROFILE`.

ciro reads the full UTF-8 input into memory and sends it before the question so providers can reuse the prefix. Profile `limits` check token budgets, not memory use. Answers stream to stdout; `--stats` reports usage on stderr even if the answer is blank or truncated. Both cases exit with an error.

## Preview a request offline

```sh
contasty --strip=none src/ | ciro --dry --stats savant 'Point me at all ugly things in this code base.'
```

`--dry` checks the same prompt, piped context and limits as a live request, without loading API credentials or contacting a provider. By default it exits silently on success and returns a nonzero status on errors.

Add `--stats` to print an estimate to stderr, even without configured limits or when the request is too large. The estimate uses `o200k_base` for the system prompt, wrapped context and question. Input checks include `margin_percent`; the context check also reserves the requested output cap (`max_tokens`, defaulting to `limits.output`). If neither is set, only input counts toward the window. Provider token counts may differ.

## Use JSON in scripts

```sh
git diff | ciro --json review@savant | jq -r '.text'
ciro --dry --json brief 'Summarize this' < context.txt | jq '.estimate.budgeted_input_tokens'
```

`--json` writes one [JSON object](schemas/output.schema.json) followed by a newline to stdout on success. It changes ciro’s output, not the prompt or the provider’s response format. Both modes include `target`, `provider` and the configured `model`.

- `type: "response"` includes the complete answer as a `text` string, `duration_ms` and token counts in `usage`. Unreported counts are `null`, not zero. ciro buffers the answer instead of printing each chunk.
- `type: "dry_run"` includes `estimate` even without configured limits. `input_tokens` is the raw estimate, `budgeted_input_tokens` includes the margin, and `max_tokens` is the effective output cap (`null` if unset). `limits` contains the profile’s budgets.

Request failures, including over-budget previews and blank, truncated or interrupted answers, produce no JSON. Check ciro’s exit status (use `set -o pipefail` in Bash pipelines). Errors and optional `--stats` stay on stderr. `--json` is for requests, not `--config-path` or `--check-config`.
