#!/usr/bin/env bash
set -euo pipefail

# --no-session alone still triggers a separate title request.
export GOOSE_DISABLE_SESSION_NAMING=true GOOSE_AUTO_COMPACT_THRESHOLD=0.0
export GOOSE_SYSTEM_PROMPT_FILE_PATH=/dev/null GOOSE_TELEMETRY_OFF=1

for question in 'Which recipe checks Rust formatting?' 'Which recipe runs the offline tests?'; do
  { cat Justfile; echo 'Include only the one matching recipe.'; echo "$question"; } |
    goose run -i - --no-profile --no-session --max-turns 1 --quiet --output-format json \
      --provider subq --model subq-savant-1.5 |
    jq -e 'select(.metadata.status == "completed") | .metadata,
      ([.messages[] | select(.role == "assistant").content[] | select(.type == "text").text] | join("") | fromjson)'
done
