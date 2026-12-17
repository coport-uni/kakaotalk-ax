# external

Git submodules. Files inside them are never edited here (CommonClaude
RepoSetup.md §3). Clone with `git clone --recurse-submodules`.

| Name         | Kind   | Source URL                         | License       | Pinned commit             | Added      | Why             |
|--------------|--------|------------------------------------|---------------|---------------------------|------------|-----------------|
| commonclaude | Common | github.com/coport-uni/CommonClaude | To be checked | Not pinned, `main` latest | 2026-12-17 | Rules and hooks |

Run `bash utils/scripts/sync_commonclaude.sh` after cloning, before a
work session and before committing, then commit the moved pointer and
`.claude/settings.json` if they changed.
