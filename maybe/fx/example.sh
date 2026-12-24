#!/usr/bin/env bash
set -euo pipefail

# fx ignores stdin when given a prompt argument. Only the last line changes.
for question in 'Which recipe checks Rust formatting?' 'Which recipe runs the offline tests?'; do
  {
    cat Justfile
    echo 'Include only the one matching recipe. Return raw JSON matching this schema:'
    cat maybe/checks.schema.json
    echo "$question"
  } | fx ask --provider "${FX_PROVIDER:-subq}" --no-save --ask --system '' --json |
    jq '.usage, (.final_output | fromjson)'
done
