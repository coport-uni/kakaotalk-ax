#!/usr/bin/env bash
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
git submodule update --init --remote external/commonclaude
mkdir -p .claude
sed 's#/.claude/hooks/#/external/commonclaude/.claude/hooks/#g' \
    external/commonclaude/.claude/settings.json > .claude/settings.json
git status --short external/commonclaude .claude/settings.json
