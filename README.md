# ciro

Context in, response out.

## Try it

```bash
cargo install --locked ciro
source <(CIRO_COMPLETE=bash ciro)  # if you want shell autocomplete
export CIRO_CONFIG="$(wget -o- https://raw.githubusercontent.com/mlavrinenko/ciro/examples/examples/subq.yaml)"
git diff | ciro dry savant -p review
git diff | ciro ask savant -p review --stats  # requires SUBQ_API_KEY
```

## Reference

```text
ciro ask    PROFILE [QUESTION | -f PATH] [-p NAME] [--stats]
ciro dry    PROFILE [QUESTION | -f PATH] [-p NAME]
ciro list   profiles | prompts | providers
ciro config path | check
```

Global options:

- `-c, --config PATH` (overrides inline `CIRO_CONFIG`): [Config schema](schemas/config.schema.json), [Example config](examples/subq.yaml)
- `--json`: [Report schema](schemas/output.schema.json)
