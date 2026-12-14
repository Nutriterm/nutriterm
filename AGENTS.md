# Working on Nutriterm

- `src/lib.rs` exposes the shared application, search and storage modules. `src/main.rs` dispatches CLI commands and starts the terminal UI.
- Keep input handling in `src/app.rs` and rendering in `src/ui/`. Update contextual help with any shortcut changes.
- `src/db.rs` owns the SQLite schema. Test changes with a new diary and a previously populated one. Preserve food IDs, portions and diary references.
- `src/import/` reads food catalogs. `src/import_csv/` handles diary exports. Keep setup and ordinary diary operations usable offline. Make network downloads explicit.
- Use a fresh temporary data directory and an isolated configuration for manual tests. Use small, synthetic fixtures. Keep personal diaries and exports out of the tree.
- Keep JSON output parseable. Send diagnostics to stderr. Test interactive and CLI behavior when a shared operation changes.
- Run the formatting, lint and test commands in the README. When dependencies change, regenerate `THIRD_PARTY_NOTICES.md` with `cargo metadata --locked --format-version 1 | python3 scripts/gen_third_party_notices.py` and review the output.
