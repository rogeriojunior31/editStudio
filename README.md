# editStudio

Mark up screenshots and hand precise, visual feedback to an AI agent.

## Layout

- `crates/editstudio-core`: the engine, with no UI. Region detection ("smart select")
  and table detection today; annotations, layout edits, image sets and feedback
  export next.

## Develop

```sh
cargo test --release
```

## License

MIT. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
