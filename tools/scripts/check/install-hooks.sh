#!/usr/bin/env bash
set -eo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../../.."
git config core.hooksPath tools/config/githooks
rm -f .git/hooks/pre-commit
chmod +x tools/config/githooks/pre-commit
echo "installed tools/config/githooks"
