# editStudio

Mark up screenshots and hand precise, visual feedback to an AI agent.

## Layout

- `crates/editstudio-core`: the engine, with no UI.
  - `detect`: region detection ("smart select") and ruled-table detection
  - `picker`: hover selection over regions, wheel steps cell → row → table
  - `note`: annotations (point, box, whole page) and undo/redo history
  - `layout`: layout editing: move/resize regions without duplicating
    pixels, movement history, rendering, minimal change export, JSON
  - next: image sets and feedback export (JSON + images) for agents

## Develop

```sh
cargo test --release
```

## License

MIT. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
