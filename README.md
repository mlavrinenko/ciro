# ciro
Context in, response out. [Example config](examples/subq.yaml) · [Config schema](schemas/config.schema.json) · [Report schema](schemas/output.schema.json)

## Try it
```bash
cargo install --locked --git https://github.com/mlavrinenko/ciro ciro
source <(CIRO_COMPLETE=bash ciro)  # optional
export CIRO_CONFIG="$(cat examples/subq.yaml)"  # from a ciro checkout
git diff | ciro dry savant -p review
git diff | ciro ask savant -p review --stats  # requires SUBQ_API_KEY
```

```text
ciro ask    PROFILE [QUESTION | -f PATH] [-p NAME] [--stats]   Stream answer; stats on stderr
ciro dry    PROFILE [QUESTION | -f PATH] [-p NAME]             Check token budgets offline
ciro list   profiles | prompts | providers
ciro config path | check
```
- `ask`, `dry`: `-p, --prompt NAME` (system prompt) · `-f, --question-file PATH` (question instead of argument)
- Global: `-c, --config PATH` (overrides inline `CIRO_CONFIG`) · `--json` (one object, incompatible with `--stats`)
