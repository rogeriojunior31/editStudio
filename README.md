# editStudio

Mark up screenshots and hand precise, visual feedback to an AI agent.

## Layout

- `crates/editstudio-core`: the engine, with no UI.
  - `detect`: region detection ("smart select") and ruled-table detection
  - `picker`: hover selection over regions, wheel steps cell → row → table
  - `note`: annotations (point, box, whole page) and undo/redo history
  - `layout`: layout editing: move/resize regions without duplicating
    pixels, movement history, rendering, minimal change export, JSON
  - `follow`: notes follow the content they sit on as blocks move; box
    notes inside a moved block become its children
  - `page`, `review`: a page (screenshot, notes, layout) and a review of
    up to 64 pages with review-level comments
  - `feedback`: exports a review for agents, see [docs/FEEDBACK.md](docs/FEEDBACK.md)
  - `project`: lossless project folder (`project.json` + `pages/<id>.png`)
    to close a review and continue later
  - `session`: the hand-off between an agent and the review UI
- `crates/editstudio-cli`: the `editstudio` command agents run, see
  [docs/AGENT-CLI.md](docs/AGENT-CLI.md)

- `skills/editstudio`: the agent skill that runs review rounds. Copy the
  folder into your agent's skills directory (for Claude Code:
  `~/.claude/skills/editstudio`).

Building a review UI? Follow [docs/UI-PROTOCOL.md](docs/UI-PROTOCOL.md).

## Develop

```sh
cargo test --release
```

## License

MIT. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
