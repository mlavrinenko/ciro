#!/usr/bin/env bash
set -euo pipefail

# --usage omits zero-valued details, including cached_tokens.
for question in 'Which recipe checks Rust formatting?' 'Which recipe runs the offline tests?'; do
  { cat Justfile; echo 'Include only the one matching recipe.'; echo "$question"; } |
    llm -m subq --no-log --usage -o reasoning_effort low --schema maybe/checks.schema.json |
    jq -e .
done
