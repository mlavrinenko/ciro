# ciro

Ask an LLM to report back on context from files and stdin. Context in, response out, [that's it](https://en.wikipedia.org/wiki/Unix_philosophy#Do_One_Thing_and_Do_It_Well). Thanks [Goose's](https://goose-docs.ai) [oi-kit-providers](https://goose-docs.ai/docs/oi-kit/reference/#oi-kit-providers) for a wide providers support.

```bash
cargo install --locked ciro # or: nix shell github:mlavrinenko/ciro

# SubQ configuration is bundled, but you still must provide an API key.
source .env && export SUBQ_API_KEY

# Ask something finally. No context attached yet, though.
ciro -- why is the sky blue?

# See an offline estimation.
ciro --dry README.md -- summarize this

# Give it some context via stdin. --stats show token usage and cache.
git diff | ciro --stats 'suggest a commit message'

# --json for scripting, its JSON schema is here: schemas/output.schema.json.
ciro --json docs.md src.rs -- find stale docs | jq

# Request JSON and validate it locally against review.json before writing to stdout.
git diff | ciro --schema review.json -- review this patch | jq -e '.approved'

# Call a specific model. This time you'll need DEEPSEEK_API_KEY exported.
ciro -m deepseek/deepseek-flash -- why is the whale blue?

# Position stdin as you wish.
cat b.txt | ciro a.txt - c.txt -- which files do you see?

# Start using your own config, based on bundled one.
ciro --install ciro.yaml

# Invent some model aliases.
cat << 'YAML' >> ciro.yaml
aliases:
  sqs: subq/subq-savant-1.5?reasoning_effort=low
  dsf: deepseek/deepseek-flash?reasoning_effort=low
YAML # Want more than aliases? Look at the schema: schemas/config.schema.json

# Call something with an alias.
ciro -c ciro.yaml dsf -- invent a whale joke
```

## Not convinced?

Yes, almost every agentic harness can do this job too, but you'll waste an hour setting up an isolated environment. It may still fail due to some weird limitations or add extra bloat to the context.

It still makes sense to use the tools you already have, so, here's how you can do it with some popular harnesses, without `ciro`.

### OpenCode

<!-- TODO -->
