# claude_test

One-off diagnostics and experiments (CommonClaude `CLAUDE.md` §3).
Production tests live in `tests/`.

| File | What it does | What was learned |
|------|--------------|------------------|
| `diag_selection/` | Rust program on the `kax` library: on an open chat window, selects all history rows with Ctrl+A and tries one clearing method per experiment (D1 to D5 and D7 to D10 of `docs/design/read_attachment_selection_not_cleared.md`, plus `probe` with no input; D10 marks the point the fix would click, without clicking), printing the highlighted bands and lines `selection_overlay` still sees. `D5a_escape_key` closes the chat window. Build with `CARGO_TARGET_DIR` outside the repository; captures go to the directory given as the second argument, never into the repository | Clicks at `x = 5`, the margin every current clearing path uses, never clear the selection; a click inside a highlighted row clears it within 100 ms, posted or real. Escape closes the chat window. Details: design note §5 Results, issue #2 |
