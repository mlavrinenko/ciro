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

Export `SUBQ_API_KEY` and save [the example](examples/subq.yaml) at the path printed by `ciro --config-path`. Or supply a [YAML or JSON config](schemas/config.schema.json) via `--config PATH` or `CIRO_CONFIG` (contents).

```sh
git diff | ciro review@savant
ciro savant -f question.md < context.txt
```

Any UTF-8 pipe works. Each request sends the full context before the question so providers can reuse the prefix. Answers stream to stdout; `--stats` goes to stderr. Optional profile `limits` enforce local token budgets.

## Preview a request offline

```sh
contasty --strip=none src/ | ciro --dry --stats savant 'Point me at all ugly things in this code base.'
```

`--dry` checks the same prompt, piped context and limits as a live request, without loading API credentials or contacting a provider. It exits silently on success and returns a nonzero status on errors.

Add `--stats` to print an estimate to stderr, even without configured limits or when the request is too large. The estimate uses `o200k_base` for the system prompt, wrapped context and question. Input checks include `margin_percent`; the context check also reserves the requested output cap (`max_tokens`, defaulting to `limits.output`). If neither is set, only input counts toward the window. Provider token counts may differ.
