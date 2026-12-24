<h1 align="center"><img src="res/logo.svg" alt="ciro" width="40" height="40" />ciro</h1>

Ask an LLM to report back on context from files and stdin. Context in, response out, [that's it](https://en.wikipedia.org/wiki/Unix_philosophy#Do_One_Thing_and_Do_It_Well). Thanks to [Goose's](https://goose-docs.ai) [oi-kit-providers](https://goose-docs.ai/docs/oi-kit/reference/#oi-kit-providers) for wide provider support.

```bash
cargo install --locked --path . # or: nix shell github:mlavrinenko/ciro

# SubQ is the bundled default. Export a key, so ciro can use it.
read -rs SUBQ_API_KEY && export SUBQ_API_KEY

# Ask a question with no context attached.
ciro -- 9 hours of vibe coding down. Should I touch some grass?

# See an offline token estimation.
ciro --dry README.md -- summarize this

# Give it some context via stdin. --stats show token usage and cache.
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
  -- they were laughing at me when I commited this. Why? |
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
```

## Not convinced yet?

It makes a perfect sense to use the tools you already have, so, here's what some popular agentic harnesses can provide you, compared to `ciro`.

| Workflow (OpenAI Chat Completions) | `ciro`<br />0.1.0 | [`fx ask`](maybe/fx/)<br />0.0.21 | [`pi -p`](maybe/pi/)<br />1.10.0 | [`opencode run`](maybe/opencode/)<br />2.4.1 |
|---|---|---|---|---|
| One request, no tools, skills or MCP | ✅ [Tool-free by design](src/request.rs#L194-L197) | ✅ [Isolated profile](maybe/fx/home/settings.json#L2-L8): [`first_call_tool_choice: none`][fx-tools], [`skill_catalog_bytes: 0`][fx-skills] | ✅ [`--no-tools --no-skills --no-mcp`][pi-tools] + [isolation flags](maybe/pi/example.sh#L7-L9) | ⚠️ [Deny all, `tools: []`](maybe/opencode/opencode.json#L4-L15) + [`--title`][oc-title]; [system MCP servers][oc-global] [can still start][oc-mcp] |
| Static system text | ✅ [None](src/request.rs#L194-L197) | ⚠️ [Runtime instructions][fx-system], model | ⚠️ [Model][pi-system] | ⚠️ [Model][oc-model] |
| Dynamic system text | ✅ None | ❌ [UTC date, Git state, workspace][fx-context] | ⚠️ [Working directory][pi-system] | ❌ [Date and environment][oc-system] |
| Reuse cached code across questions | ✅ [Automatic key](src/request.rs#L255-L271) | ⚠️ [Custom key][fx-key], same day and Git state | ✅ [Custom key][pi-params], same directory | ⚠️ [Custom key][oc-body], same day and environment |
| Request strict JSON Schema | ✅ [`--schema`](res/config.yaml#L8-L14) + [local validation](src/request.rs#L243-L249) | ❌ [Prompt only][fx-format] | ✅ [`samplingParams`][pi-params], no local validation | ✅ [`body`][oc-body], no local validation |
| Stdin cap (4M-token target) | ✅ [Configurable token budget](src/limits.rs#L6-L22) | ❌ [8 MiB][fx-limit] (≈2.1M code tokens) | ✅ [No fixed cap][pi-stdin] | ✅ [No fixed cap][oc-stdin] with [auto-compaction off][oc-compact] |

Prefix caching depends on the provider. The same key won’t preserve a hit if the date or other text before the code changes.
The token estimate uses the median token density of these four codebases ([`o200k_base`](src/limits.rs#L65-L66)).

[fx-tools]: https://github.com/vercel-labs/fx/blob/v0.0.21/src/gateway/function_tools.zig#L58-L61
[fx-skills]: https://github.com/vercel-labs/fx/blob/v0.0.21/src/core/skills/skill_runtime.zig#L6595-L6599
[fx-system]: https://github.com/vercel-labs/fx/blob/v0.0.21/src/builtins/commands.zig#L429
[fx-context]: https://github.com/vercel-labs/fx/blob/v0.0.21/src/builtins/context.zig#L4755-L4793
[fx-key]: https://github.com/vercel-labs/fx/blob/v0.0.21/src/gateway/chat_completions_protocol.zig#L905-L910
[fx-format]: https://github.com/vercel-labs/fx/blob/v0.0.21/src/core/config/configured_provider.zig#L70-L80
[fx-limit]: https://github.com/vercel-labs/fx/blob/v0.0.21/src/core/cli/cli_ask.zig#L831
[pi-tools]: https://github.com/earendil-works/pi/blob/v1.10.0/packages/coding-agent/src/cli/args.ts#L369-L393
[pi-system]: https://github.com/earendil-works/pi/blob/v1.10.0/packages/coding-agent/src/core/system-prompt.ts#L201-L203
[pi-params]: https://github.com/earendil-works/pi/blob/v1.10.0/packages/ai/src/api/openai-completions.ts#L921-L925
[pi-stdin]: https://github.com/earendil-works/pi/blob/v1.10.0/packages/coding-agent/src/main.ts#L83-L102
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
# Just loads .env automatically and uses Nix to provision the recipe's harness.
just maybe/fx
just maybe/pi
just maybe/opencode
FX_PROVIDER=deepseek just maybe/fx  # use DEEPSEEK_API_KEY instead
```
