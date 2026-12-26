<h1 align="center"><img src="res/logo.svg" alt="ciro" width="40" height="40" />ciro</h1>

Ask an LLM to report back on context from files and stdin. Context in, response out, [that's it](https://en.wikipedia.org/wiki/Unix_philosophy#Do_One_Thing_and_Do_It_Well). Thanks to [Goose's](https://goose-docs.ai) [oi-kit-providers](https://goose-docs.ai/docs/oi-kit/reference/#oi-kit-providers) for wide provider support.

```bash
cargo install --locked ciro # or: nix shell github:mlavrinenko/ciro
ciro --install # Save the bundled config in your OS's user config directory.

# SubQ is the bundled default. Export a key, so ciro can use it.
read -rs SUBQ_API_KEY && export SUBQ_API_KEY

# Ask a question with no context attached.
ciro -- 9 hours of vibe coding down. Should I touch some grass?

# See an offline token estimation.
ciro --dry README.md -- summarize this
# --dry --json includes the full prompt and cache key.
ciro --dry --json README.md -- summarize this | jq -r .cache_key

# Give it some context via stdin. --stats shows token usage and cache.
git show HEAD --format= | ciro --stats 'suggest a conventional commit message'

# --json for scripting, see schemas/output.schema.json.
ciro --json README.md src/lib.rs -- find stale docs | jq

# Review the last commit with the whole repository as context.
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
curl -fsSL https://www.schemastore.org/sarif-2.1.0.json | \
    jq 'del(.. | .uniqueItems?)' > "$tmp/sarif.json"
{
  printf "<sources>\n%s\n</sources>" "$(git ls-files -z | xargs -0 head -n -0)"
  printf "<commit-changes>\n%s\n</commit-changes>" "$(git show HEAD)"
} |
  ciro --schema "$tmp/sarif.json" \
  -- they were laughing at me when I committed this. Why? |
  jq '.runs[0].results // []'

# Call a specific model.
read -rs DEEPSEEK_API_KEY && export DEEPSEEK_API_KEY
ciro -m deepseek/deepseek-flash -- why is the whale blue?

# Position stdin as you wish.
cat Cargo.toml | ciro README.md - LICENSE -- which files do you see?

# Create a config based on the bundled one.
ciro --install "$tmp/ciro.yaml"

# Invent some model aliases.
cat << 'YAML' >> "$tmp/ciro.yaml"
aliases:
  sqs: subq/subq-savant-1.5
  dsf: deepseek/deepseek-flash?reasoning_effort=low
YAML
# For more than aliases, see schemas/config.schema.json.

# Call something by an alias.
ciro -c "$tmp/ciro.yaml" -m dsf -- invent a whale joke
ciro -c "$tmp/ciro.yaml" --dry --json -m dsf README.md -- summarize 2>&1 | jq -r 'select(.estimate) | .alias // "sqs"'
```

## Not convinced yet?

It makes perfect sense to use the tools you already have.

| Criteria (OpenAI Chat Completions) | `ciro`<br />[0.1.0](https://github.com/mlavrinenko/ciro) | [`llm`](maybe/llm/)<br />[0.38](https://github.com/simonw/llm) | [`goose run`](maybe/goose/)<br />[1.64.0](https://github.com/aaif-goose/goose) | [`fx ask`](maybe/fx/)<br />[0.0.21](https://github.com/vercel-labs/fx) | [`pi -p`](maybe/pi/)<br />[1.10.0](https://github.com/earendil-works/pi) | [`opencode run`](maybe/opencode/)<br />[2.4.1](https://github.com/anomalyco/opencode) |
|---|---|---|---|---|---|---|
| 1 binary | ✅ Rust | ❌ [Python][llm-python] | ✅ [Rust][goose-binary] | ✅ [Zig][fx-binary] | ⚠️ [Bun binary + assets and native helpers][pi-binary] | ✅ [Bun binary][oc-binary] |
| One inference, no tools, skills or MCP | ✅ [Tool-free by design](src/request.rs#L256-L259) | ✅ [By default][llm-tools] | ⚠️ [Disable titles][goose-title], [`--no-profile`][goose-profile], [`tools: []`](maybe/Justfile); [skill list remains][goose-skills] | ✅ [Isolated profile](maybe/fx/home/settings.json#L2-L8): [`first_call_tool_choice: none`][fx-tools], [`skill_catalog_bytes: 0`][fx-skills] | ✅ [`--no-tools --no-skills --no-mcp`][pi-tools] + [isolation flags](maybe/pi/example.sh#L7-L9) | ⚠️ [Deny all, `tools: []`](maybe/opencode/opencode.json#L4-L15) + [`--title`][oc-title]; [system MCP servers][oc-global] [can still start][oc-mcp] |
| Static system text | ✅ [Empty](src/request.rs#L256-L259) | ✅ [None][llm-system] | ⚠️ [Skill descriptions][goose-skills] even with an [empty base prompt][goose-system] | ⚠️ [Runtime instructions][fx-system], model | ⚠️ [Model][pi-system] | ⚠️ [Model][oc-model] |
| Dynamic text | ✅ None | ✅ None | ⚠️ [Time and working directory][goose-context] after the prompt | ❌ [UTC date, Git state, workspace][fx-context] | ⚠️ [Working directory][pi-system] | ❌ [Date and environment][oc-system] |
| Prompt cache key across questions | ✅ [Derived from model and context](src/request.rs#L163-L185) in [`request_params` or `request_headers`](src/request.rs#L237-L248) | ⚠️ [Caller-supplied header][llm-headers] if the provider accepts it | ✅ [Caller-supplied body field][goose-params], same skill list | ⚠️ [Caller-supplied body field][fx-key], same day and Git state | ✅ [Caller-supplied body field][pi-params], same directory | ⚠️ [Caller-supplied body field][oc-body], same day and environment |
| Request strict JSON Schema | ✅ [`--schema`](res/config.yaml#L8-L14) + [local validation](src/request.rs#L301-L307) | ⚠️ [`--schema`][llm-schema] omits `strict`; no local validation | ✅ [`request_params`][goose-params], no local validation | ❌ [Prompt only][fx-format] | ✅ [`samplingParams`][pi-params], no local validation | ✅ [`body`][oc-body], no local validation |
| Stdin cap (4M-token target) | ✅ [Configurable token budget](src/limits.rs#L6-L22) | ✅ [No fixed cap][llm-stdin] | ✅ [No fixed cap][goose-stdin] with [auto-compaction off][goose-compact] | ❌ [8 MiB][fx-limit] (≈2M code tokens) | ✅ [No fixed cap][pi-stdin] | ✅ [No fixed cap][oc-stdin] with [auto-compaction off][oc-compact] |

[llm-python]: https://github.com/simonw/llm/blob/0.38/pyproject.toml#L10
[llm-tools]: https://github.com/simonw/llm/blob/0.38/llm/default_plugins/openai_models.py#L1640-L1654
[llm-system]: https://github.com/simonw/llm/blob/0.38/llm/models.py#L746-L757
[llm-headers]: https://github.com/simonw/llm/blob/0.38/llm/default_plugins/openai_models.py#L1612-L1613

[llm-schema]: https://github.com/simonw/llm/blob/0.38/llm/default_plugins/openai_models.py#L1635-L1639
[llm-stdin]: https://github.com/simonw/llm/blob/0.38/llm/cli.py#L843-L852
[goose-binary]: https://github.com/aaif-goose/goose/blob/v1.64.0/.github/workflows/build-cli-linux.yml#L184-L192

[goose-title]: https://github.com/aaif-goose/goose/blob/v1.64.0/crates/goose/src/config/base.rs#L1370
[goose-profile]: https://github.com/aaif-goose/goose/blob/v1.64.0/crates/goose-cli/src/session/builder.rs#L571-L598
[goose-skills]: https://github.com/aaif-goose/goose/blob/v1.64.0/crates/oi-kit-agent/src/skills/operation.rs#L307-L327
[goose-system]: https://github.com/aaif-goose/goose/blob/v1.64.0/crates/goose-cli/src/session/builder.rs#L630-L644
[goose-context]: https://github.com/aaif-goose/goose/blob/v1.64.0/crates/goose/src/agents/moim.rs#L97-L118
[goose-params]: https://github.com/aaif-goose/goose/blob/v1.64.0/crates/oi-kit-providers/src/openai.rs#L1062-L1075
[goose-stdin]: https://github.com/aaif-goose/goose/blob/v1.64.0/crates/goose-cli/src/cli.rs#L2104-L2115
[goose-compact]: https://github.com/aaif-goose/goose/blob/v1.64.0/crates/goose/src/context_mgmt/mod.rs#L135-L143
[fx-binary]: https://github.com/vercel-labs/fx/blob/v0.0.21/README.md#L16

[fx-tools]: https://github.com/vercel-labs/fx/blob/v0.0.21/src/gateway/function_tools.zig#L58-L61
[fx-skills]: https://github.com/vercel-labs/fx/blob/v0.0.21/src/core/skills/skill_runtime.zig#L6595-L6599
[fx-system]: https://github.com/vercel-labs/fx/blob/v0.0.21/src/builtins/commands.zig#L429
[fx-context]: https://github.com/vercel-labs/fx/blob/v0.0.21/src/builtins/context.zig#L4755-L4793
[fx-key]: https://github.com/vercel-labs/fx/blob/v0.0.21/src/gateway/chat_completions_protocol.zig#L905-L910
[fx-format]: https://github.com/vercel-labs/fx/blob/v0.0.21/src/core/config/configured_provider.zig#L70-L80
[fx-limit]: https://github.com/vercel-labs/fx/blob/v0.0.21/src/core/cli/cli_ask.zig#L831
[pi-binary]: https://github.com/earendil-works/pi/blob/v1.10.0/scripts/build-binaries.sh#L134-L161

[pi-tools]: https://github.com/earendil-works/pi/blob/v1.10.0/packages/coding-agent/src/cli/args.ts#L369-L393
[pi-system]: https://github.com/earendil-works/pi/blob/v1.10.0/packages/coding-agent/src/core/system-prompt.ts#L201-L203
[pi-params]: https://github.com/earendil-works/pi/blob/v1.10.0/packages/ai/src/api/openai-completions.ts#L921-L925
[pi-stdin]: https://github.com/earendil-works/pi/blob/v1.10.0/packages/coding-agent/src/main.ts#L83-L102
[oc-binary]: https://github.com/anomalyco/opencode/blob/v2.4.1/packages/cli/script/build.ts#L207-L214

[oc-global]: https://github.com/anomalyco/opencode/blob/v2.4.1/packages/core/src/config/discovery.ts#L73-L90
[oc-mcp]: https://github.com/anomalyco/opencode/blob/v2.4.1/packages/core/src/mcp/index.ts#L913-L927
[oc-model]: https://github.com/anomalyco/opencode/blob/v2.4.1/packages/core/src/plugin/identity.ts#L10-L25
[oc-body]: https://github.com/anomalyco/opencode/blob/v2.4.1/packages/ai/src/route/transport/http.ts#L26-L34
[oc-title]: https://github.com/anomalyco/opencode/blob/v2.4.1/packages/core/src/session/runner/llm.ts#L202-L205
[oc-system]: https://github.com/anomalyco/opencode/blob/v2.4.1/packages/core/src/instructions/builtins.ts#L24-L50
[oc-stdin]: https://github.com/anomalyco/opencode/blob/v2.4.1/packages/cli/src/util/io.ts#L5-L13
[oc-compact]: https://github.com/anomalyco/opencode/blob/v2.4.1/packages/core/src/session/compaction.ts#L298-L307

Want to run some tests yourself? Take a look at [the recipes](maybe/Justfile).

```bash
# Two paid SubQ calls per example (SUBQ_API_KEY).
# Just loads .env automatically and uses Nix to provision each CLI.
just maybe/llm
just maybe/goose
just maybe/fx
just maybe/pi
just maybe/opencode
FX_PROVIDER=deepseek just maybe/fx  # use DEEPSEEK_API_KEY instead
```
