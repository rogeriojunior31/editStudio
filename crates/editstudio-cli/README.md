# editstudio

The command line of [editStudio](https://github.com/rogeriojunior31/editStudio): your AI agent screenshots the UI it built (a window, a screen or a web page by URL, on several devices), opens a review, and gets back numbered notes with exact pixel coordinates, an annotated image, close-ups and the text in each marked area.

```sh
cargo install editstudio       # this command
cargo install editstudio-app   # the review window it opens (Windows)
editstudio setup               # the agent skill for Claude Code
editstudio doctor
```

A round, as the agent runs it:

```sh
editstudio new review --page home=http://localhost:5173 --devices mobile,desktop
editstudio review review --output round-1   # opens the window, waits for the person
editstudio recapture review                 # the next round
```

Every command prints one JSON object. See the [CLI reference](https://github.com/rogeriojunior31/editStudio/blob/main/docs/AGENT-CLI.md) and the [feedback format](https://github.com/rogeriojunior31/editStudio/blob/main/docs/FEEDBACK.md). The installer and portable zip are on the [releases page](https://github.com/rogeriojunior31/editStudio/releases).

MIT licensed.
