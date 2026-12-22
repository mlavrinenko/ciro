# ciro

**C**ontext **i**n, **r**esponse **o**ut.

How much of a file can you rewrite before Git stops recognizing it in a fake mustache?

```sh
git clone --depth 1 https://github.com/git/git
contasty --strip none git/diffcore-rename.c git/diffcore.h |
  ciro savant 'I renamed a file and rewrote half of it. Can Git still catch me? Show me the math and one way to fool it.'
```

[contasty](https://github.com/mlavrinenko/contasty) bundles the source. ciro sends one request to your chosen model and streams the answer to stdout. No chat history, repository scanning, tools, or local cache. Any command that writes UTF-8 text can replace `contasty`.

## Try it locally

From this checkout, with Rust 1.95+ or Nix:

```sh
cargo install --locked --path .
# Or run without installing:
nix run . -- --help
```

After publication, the corresponding install and run commands will be `cargo install --locked ciro` and `nix run github:mlavrinenko/ciro -- --help`.

### First request with SubQ

Export `SUBQ_API_KEY` in your shell. Use [the example](examples/subq.yaml) directly; there are no built-in providers or profiles.

```sh
ciro --config examples/subq.yaml --check-config
ciro --config examples/subq.yaml savant 'What is this program for?' < src.rs
```

To use `ciro savant` from anywhere, put this in your user config or export `CIRO_CONFIG` with the document as its value:

```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/mlavrinenko/ciro/main/schemas/config.schema.json
providers:
  subq:
    name: subq
    display_name: SubQ
    engine: openai
    base_url: https://api.subq.ai/v1
    api_key_env: SUBQ_API_KEY
    models:
      - name: &savant subq-savant-1.5

profiles:
  savant:
    provider: subq
    model:
      model_name: *savant
      request_params:
        prompt_cache_key: "{cache_key}"

prompts:
  review: |
    Review the diff for bugs. Prioritize correctness over style.
    For each finding, give a concrete input that triggers it.
```

This example uses [SubQ Chat Completions](https://docs.subq.ai/endpoints/chat-completions-api/) through the upstream `openai` engine. The full input goes to the configured endpoint on **every request**. Review the input and the provider's [retention policy](https://docs.subq.ai/using-the-api/data-retention/) before sending private code.

## Usage

```sh
ciro savant 'Explain this' < error.log
git diff | ciro review@savant
git diff | ciro review@savant 'Focus on the parser' > findings.md
ciro savant --prompt-file question.md < input.txt
ciro savant 'What is a three-way merge?'
```

- `[prompt@]profile` selects a profile and optionally replaces its `system` text with a named system prompt. You can omit the question when you have both system instructions and piped context.
- A positional question is always literal, even if a file with that name exists. Use `-f` / `--prompt-file` to read a question from disk.
- Only answer text goes to stdout. Errors and `--stats` go to stderr. Check the exit code: a stream can fail after producing partial output.

### Asking several questions cheaply

```sh
contasty --strip none git/diffcore-rename.c git/diffcore.h > git-context.txt
ciro --stats savant 'What is the default similarity threshold?' < git-context.txt
ciro --stats savant 'When is the expensive search skipped?' < git-context.txt
```

ciro puts the unchanged context **before** the question. If a provider accepts a cache/session parameter, set its value in the profile's `model.request_params` to the exact string `"{cache_key}"`. ciro replaces it with a deterministic digest of the model name, system prompt, and context prefix, never the question. It does not add provider-specific parameters on its own. Omit the parameter for providers that don't support it.

For example, in a two-question run over ciro's own source, SubQ reported this on the second request:

```text
Input: 3815  Cached: 3712 (97.3%)  Output: 152  Duration: 2.10s
```

Hits and billing depend on the provider. `Cached: n/a` means the provider or adapter didn't report cache reads; `0` means it reported a miss. Keep file order, formatting and system instructions stable across requests.

## Configuration

ciro reads **one** YAML or JSON document, in this order:

1. `-c PATH` / `--config PATH` — only that file.
2. `CIRO_CONFIG` — the document itself, not a path.
3. The platform's user config: `$XDG_CONFIG_HOME/ciro/config.yaml` (normally `~/.config/ciro/config.yaml`) on Linux, `~/Library/Application Support/ciro/config.yaml` on macOS, or `%APPDATA%\ciro\config.yaml` on Windows.

No merging, fallback on errors, project config discovery or automatic `.env` loading. The first two modes never look up the user config directory. Only use trusted configurations: they choose both the destination and the credential environment variable.

```sh
export CIRO_CONFIG="$(cat examples/subq.yaml)"
ciro --check-config
printf '2 + 2' | ciro savant 'Evaluate this expression'
```

`--check-config` checks the document, provider definitions and profile references offline. It doesn't resolve credentials, instantiate providers or verify model availability.

| Section | Contents |
| --- | --- |
| `providers` | Named [Goose declarative provider definitions](https://docs.rs/oi-kit-providers/0.1.0-alpha.16/oi_kit_providers/declarative/struct.DeclarativeProviderConfig.html). Use the same fields as upstream, including `name`, `engine`, `display_name`, `base_url` and `models`. |
| `profiles` | Each has a `provider` key, `model` and optional `system` text. `model` can be a string (e.g. `model: subq-savant-1.5`) or an upstream [ModelConfig](https://docs.rs/oi-kit-provider-types/0.1.0-alpha.16/oi_kit_provider_types/model/struct.ModelConfig.html) object with `model_name`. `toolshim` defaults to `false`. |
| `prompts` | Optional map of names to system prompt strings. YAML block scalars, anchors and aliases work within a document. |

ciro rejects unknown top-level and profile fields. Provider and model settings follow `oi-kit-providers` semantics: some engines may ignore unsupported fields. The [config schema](schemas/config.schema.json) and standalone [provider](schemas/provider.schema.json), [profile](schemas/profile.schema.json) and [prompt](schemas/prompt.schema.json) schemas provide editor hints, not an exhaustive upstream contract. Use a local schema path for offline editing.

**Migrating from the MVP:** move the contents of `providers/*.json` and `profile/*.json` under the corresponding plural keys, using filenames without extensions as names. Put `prompts/*.md` contents under `prompts` as YAML block strings. The old directories are no longer searched.

## Development

`nix develop` provides Rust, Just and nixfmt. Run `just` to list recipes. `just check` runs parallel formatting checks first, then Clippy, tests and the Nix check in parallel. `just schemas` regenerates the JSON schemas. Tests use a loopback server and don't need an API key.

Live tests are separate, **paid** and opt-in. With `SUBQ_API_KEY` exported, run `just smoke` or `just cache-test` (requires `contasty`). To load a local key for just that recipe, use `just --dotenv-path .env cache-test`. The latter sends `src.rs`, `config.rs` and `schema.rs` twice, using the example's output-capped `brief` profile. Reasoning can consume the cap before an answer is produced.

The release workflow targets Linux and macOS on x86-64 and ARM64, and Windows on x86-64. The Nix flake uses 26.11 chilled and supports Linux on both architectures and macOS on Apple Silicon. For Intel macOS, use Cargo or the native release archive.
