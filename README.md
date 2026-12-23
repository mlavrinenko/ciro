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

## Not convinced?

It still makes a perfect sense to utilize the tools you already have, so, here's how you can get alike results without installing `ciro`.

### OpenCode

<!-- TODO -->
