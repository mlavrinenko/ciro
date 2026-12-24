#!/usr/bin/env bash
set -euo pipefail

# Pi trims stdin before appending prompt arguments, so pipe the question too.
for question in 'Which recipe checks Rust formatting?' 'Which recipe runs the offline tests?'; do
  { cat Justfile; echo "$question"; } |
    pi -p --mode json --model subq/subq-savant-1.5 --offline --no-session \
      --no-approve --no-tools --no-mcp --no-extensions --no-skills --no-context-files \
      --system-prompt 'Include only the one matching recipe.' |
    jq -e 'select(.type == "message_end" and .message.role == "assistant") |
      .message | .usage, ([.content[] | select(.type == "text").text] | join("") | fromjson)'
done
