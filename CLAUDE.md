# editStudio

## Before every commit

CI fails on any of these, so run all three and leave them green:

```sh
cargo fmt --all                                               # CI runs: cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

- Formatting follows `rustfmt.toml` (140 columns, compact). Run `cargo fmt --all` to format; don't hand-format around it.
- The app crate embeds the built frontend: after changing `app/src`, run `npm run build` in `app` before building Rust.
- Commits: Conventional Commits, in English, specific about what changed (`fix(cli): keep a hand-edited skill on setup --remove`, not `fix: bugs`).

## Gotchas

- **Skill copy.** `skills/editstudio/` (SKILL.md and `references/`) is the source; `crates/editstudio-cli/skill/` is the copy embedded in the build, listed file by file in `SKILL_FILES` (`setup.rs`). Edit the source, then copy the folder over (a test fails when they differ or a file is missing from the list).
- **Version bump.** Change `[workspace.package] version` and the four `[workspace.dependencies]` versions in `Cargo.toml` together (`scripts/package.ps1` refuses drift). `tauri.conf.json` takes its version from Cargo.
- **App dev mode.** `npm run dev:app` in `app`, not `npm run tauri dev`: the app's default `custom-protocol` feature serves the embedded frontend, which `dev:app` turns off to load Vite.
- **MCP server (`editstudio mcp`, `crates/editstudio-cli/src/mcp.rs`).** Stdout is the protocol stream: tools run the CLI as a subprocess and read its JSON, so never print from the server itself. Test it with `npx @modelcontextprotocol/inspector --cli <exe> mcp --method tools/list`.
- **Install tests touch the real machine.** `editstudio setup`, the installer and Scoop change the user PATH, `~/.claude/skills/editstudio` and the MCP clients' config files. Test them against a temporary install folder and temporary `USERPROFILE`, `APPDATA`, `LOCALAPPDATA` and `CODEX_HOME`, or back up and restore what they change.
- **Publishing is the person's call.** Pushing, tagging, GitHub releases and crates.io publishes need explicit approval each time (a crates.io version can never be deleted).
