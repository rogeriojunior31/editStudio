# editstudio-app

The review window of [editStudio](https://github.com/rogeriojunior31/editStudio) (Tauri 2, Windows): the person marks up the screenshots an AI agent sent (detected regions, points, boxes, arrows, drawings, moved blocks) and sends the notes back.

```sh
cargo install editstudio editstudio-app
```

Both land in Cargo's bin folder, where `editstudio review` finds the app. You do not start it yourself: the agent runs `editstudio review`. Needs the Microsoft Edge WebView2 runtime (part of Windows 11). The frontend ships prebuilt in this package, so no Node.js is needed.

MIT licensed.
