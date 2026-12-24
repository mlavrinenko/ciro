#!/usr/bin/env bash
set -euo pipefail

# OpenCode prepends prompt arguments to stdin. A fixed title skips the title request.
for question in 'Which recipe checks Rust formatting?' 'Which recipe runs the offline tests?'; do
  { cat Justfile; echo "$question"; } |
    opencode run --standalone --agent query --title Query --format json -m subq/subq-savant-1.5 |
    jq -es '(.[] | select(.type == "step_finish").part.tokens),
      ([.[] | select(.type == "text").part.text] | join("") | fromjson)'
done
