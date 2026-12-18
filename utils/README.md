# utils

Helper programs and scripts that support the work but are not part of
`kax` itself (CommonClaude RepoSetup.md §4).

## scripts

| File                             | Purpose                                                                                       |
|----------------------------------|-----------------------------------------------------------------------------------------------|
| `scripts/sync_commonclaude.sh`   | Moves `external/commonclaude` to the newest `main` and regenerates `.claude/settings.json`     |
| `scripts/rust_lint_hook.sh`      | PostToolUse hook: `rustfmt --check` on new `.rs` files and on files that were clean at `HEAD` |

Register `rust_lint_hook.sh` in `.claude/settings.local.json`, which is
not committed:

```json
{
  "hooks": {
    "PostToolUse": [
      {
        "matcher": "Write|Edit",
        "hooks": [
          {
            "type": "command",
            "command": "bash \"$CLAUDE_PROJECT_DIR\"/utils/scripts/rust_lint_hook.sh",
            "timeout": 30
          }
        ]
      }
    ]
  }
}
```

## bin

Empty. The `kax` release binary is not stored here: it is built from
this repository, or downloaded from the release page and checked
against `checksums.txt`.
