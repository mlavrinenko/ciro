# ciro

Want to send a big slice of your project to an LLM and get a report on it?

Almost every agentic harness can do that too, but you'll waste an hour setting up an isolated environment. It may still fail due to some weird limitations or add extra bloat to the context. And why do we even need an agentic harness for that? [DOTADIW](https://en.wikipedia.org/wiki/Unix_philosophy#Do_One_Thing_and_Do_It_Well) is crying these days.

## Try `ciro`

```bash
# 1. Set things up for the first query:
cargo install --locked ciro
# or: nix shell github:mlavrinenko/ciro
export CIRO_CONFIG=$(cat << 'YAML'
providers:
  subq:
    name: subq
    display_name: SubQ
    engine: openai
    base_url: https://api.subq.ai/v1
    api_key_env: SUBQ_API_KEY
profiles:
  savant: {provider: subq, model: subq-savant-1.5}
prompts:
  review: Review this code for bugs. Cite the file and function for each finding.
YAML
) # SubQ's Savant has a 4M-token context window

# 2. Prepare your context:
git ls-files -z | xargs -0 head -n -0 > context.txt

# 3. Test and ask:
ciro dry savant -p review < context.txt
ciro ask savant -p review --stats < context.txt # requires SUBQ_API_KEY
# with bring your own config file too
ciro -c meeples.yaml ask agi "Point me at all stale documentation sections" < context.txt
# use it in scripts
ciro ask savant -p review --json < context.txt | jq
```

## Reference

- [Config schema](schemas/config.schema.json) ([example](examples/subq.yaml))
- [Report schema](schemas/output.schema.json)
- Provider support comes from [Goose's oi-kit-providers](https://goose-docs.ai/docs/oi-kit/concepts/providers/) crate.
- Put `source <(CIRO_COMPLETE=bash ciro)` into your shell rc file if you want autocompletion.

## Boring stuff

- License: [MIT](LICENSE)
- As you may suspect it: yes, the code is written by an AI agent.
