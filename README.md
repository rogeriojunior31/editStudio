<p align="center">
  <img src="docs/images/icon.png" width="96" alt="editStudio icon">
</p>
<h1 align="center">editStudio</h1>
<p align="center"><b>Point at the screen. Your AI agent gets it right.</b></p>
<p align="center">Your agent screenshots the UI it just built, you mark it up (click, box, draw, drag blocks to where they belong),<br>and it gets back numbered notes with exact pixel coordinates, an annotated image and close-ups.</p>

<p align="center">
  <a href="LICENSE"><img alt="MIT license" src="https://img.shields.io/badge/license-MIT-7c6cff"></a>
  <img alt="Windows" src="https://img.shields.io/badge/Windows-10%20%C2%B7%2011-7c6cff">
  <img alt="Built with Rust and Tauri" src="https://img.shields.io/badge/built%20with-Rust%20%C2%B7%20Tauri-7c6cff">
  <img alt="Runs locally" src="https://img.shields.io/badge/runs-100%25%20locally-7c6cff">
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#how-a-round-works">How it works</a> ·
  <a href="#features">Features</a> ·
  <a href="#what-the-agent-receives">What the agent receives</a> ·
  <a href="#other-agents-mcp">MCP</a> ·
  <a href="docs/AGENT-CLI.md">CLI reference</a>
</p>
<p align="center"><b>English</b> · <a href="README.pt-BR.md">Português (Brasil)</a></p>

<p align="center">
  <img src="docs/images/round.gif" width="960" alt="A review round in editStudio: a box around the churn card with a comment, a point on the Export button, a circle drawn around a spike in the chart, the date filter dragged next to the title, Finish & send to AI, then the next round compared with a before/after slider">
</p>
<p align="center"><sub>↑ The agent opens a review of the dashboard it built → you box, point, circle and drag → <b>Finish & send to AI</b> → the agent fixes it and brings it back → you compare before and after</sub></p>

## Why

"Move the button on the right a bit to the left." "That card, the second one, make it red." With an AI agent you know exactly what you want, yet you spend paragraphs describing **where** and **how much**, and it still edits the wrong thing.

editStudio puts the feedback on the screenshot itself. Every note has a number and a place, the agent waits while you review, and your notes come back as data it can act on, not as prose it has to guess at.

|                          | Describing it in chat                  | With editStudio                                                 |
| ------------------------ | -------------------------------------- | --------------------------------------------------------------- |
| **Point at something**   | "the button near the top right"        | One click: exact pixel coordinates and a close-up               |
| **Change the layout**    | "move it left a bit, maybe 20% bigger" | Drag and resize the block; both rectangles are recorded         |
| **Many changes at once** | One long message, things get missed    | Numbered notes, each tied to its spot on the image              |
| **Mobile and desktop**   | Two screenshots pasted by hand         | One URL taken on every device, a page each                      |
| **Did it work?**         | Squint at the new screenshot           | Before/after slider against the round you reviewed              |
| **Hand it over**         | Paste an image, then type              | The agent opens the review and gets your notes when you finish  |

## How a round works

```text
agent: editstudio new review --page home=http://localhost:5173 --devices mobile,desktop
agent: editstudio review review --output round-1     ← opens the window and waits
  you: mark up the pages, click "Finish & send to AI"
agent: reads round-1/feedback.json, changes the code
agent: editstudio recapture review                   ← same URLs, same devices: next round
```

The [agent skill](skills/editstudio/SKILL.md) teaches Claude Code, Codex and Antigravity (or any agent that runs shell commands) to do this on its own. You say *"let me review the dashboard before you ship it"*; the agent captures, opens the review and applies what you marked.

## Features

### Mark it up

| Tool | Key | What it is for |
| --- | --- | --- |
| **Select region** | `V` | Hover to see what editStudio detected under the pointer, scroll to grow or shrink the selection, click to comment. On any image, smart select finds the object under the pointer (MobileSAM, on your machine). |
| **Point** | `P` | One exact pixel: "this icon". |
| **Box** | `B` | Any area you drag. |
| **Arrow** | `A` | "From here to there". |
| **Draw** | `D` | Circle the thing, freehand. |
| **Move block** | `M` | Drag or resize part of the page to where it should be. The move itself is the request, with both rectangles in the feedback. |
| **Hide** | `H` | Drag over private data (emails, keys, customer names) to pixelate it for good. The agent never sees what was there, only that it was hidden on purpose. |

<p align="center">
  <img src="docs/images/review.png" width="860" alt="The editStudio review window: a dashboard screenshot with six numbered notes (regions, a point, a drawing, an arrow and a moved block), the pages of the review on the left and the notes on the right">
</p>

A note can carry an image of its own (attach or paste one): a reference, a mockup, "make it look like this". Plus page notes, review-wide notes, a pen color and size for drawings, zoom (`Ctrl +`/`-`/`1`), undo and redo, and a command palette (`Ctrl+K`). Notes are never drawn into the screenshot: the agent gets the clean original, an annotated copy and a close-up per note.

### Web pages, the way users see them

The agent can take a page by URL instead of a screenshot file. Pages are taken whole, even very tall ones, in Firefox or any Chromium browser (Edge, Chrome, Brave, Helium), your default browser first.

- `--devices mobile,tablet,desktop` takes the same URL on each screen, a page each.
- `--theme light|dark` picks the color scheme.
- `--do click:#menu --do wait:300` opens a menu or a dialog first (real mouse input, so hover states show too).
- `editstudio login <url>` signs in once, on editStudio's own browser profile, for pages behind a login. Your everyday browser profile is never touched.
- `recapture` takes every page again the way it was taken, for the next round.

<p align="center">
  <img src="docs/images/responsive.png" width="860" alt="The mobile version of the same dashboard in the review window, with notes that the menu is missing and the cards run off the screen">
</p>

### Before and after

When the agent brings a page back for the next round, the version you reviewed stays with it. Compare them **side by side** or with a **slider**, and check that what you asked for is what changed.

<p align="center">
  <img src="docs/images/compare.png" width="860" alt="Before and after slider: the old orange chart on the left, the new purple chart on the right, churn now in red">
</p>

### Options side by side

Ask the agent for two or three versions of a screen and it builds each one, then opens them as options of one choice (`--choice "Header layout"`). You compare them side by side, pick one, or leave a note on one saying why none fits. The agent keeps the winner and throws the others away.

### Sprite sheets and GIFs

Game art too: a sprite sheet (its frames found on their own, or `--grid 96x96`) or an animated GIF opens in a player. Step through frames with `J` `K` `L`, as in a video editor, and note the frame that is wrong. The feedback says which animation and which frame.

<p align="center">
  <img src="docs/images/sprite-player.png" width="860" alt="The sprite player on frame 5 of 8 of a hopping slime, with a note on that frame">
</p>

### And also

| | |
| --- | --- |
| **Apps and screens** | `editstudio capture --window "My App"` or `--monitor` for desktop apps; `editstudio windows` lists what can be taken. |
| **Rounds, not files** | A project holds up to 64 pages with their notes. Close the window and pick it up later with `editstudio open`. |
| **Text included** | Each marked area also carries the text in it, read offline with Windows' own OCR, so the agent can find "Churn 2.3%" in the code instead of guessing. |
| **Local** | Capture, detection, smart select, text reading and the review run on your machine. Nothing is uploaded. |
| **Made for agents** | Every command prints one JSON object, with stable error codes and exit codes; `editstudio doctor` checks the setup. |

## What the agent receives

When you finish, the agent gets a folder: `feedback.json`, and for each page the original, the annotated image below and a close-up per note.

<p align="center">
  <img src="docs/images/agent-view.png" width="860" alt="The annotated image the agent receives: numbered boxes, a drawing, an arrow, a point and a moved block on the dashboard">
</p>

```jsonc
{
  "format": "editstudio-feedback",
  "title": "Acme dashboard",
  "notes": ["Keep the light theme; dark mode comes later."],
  "pages": [{
    "id": "home-desktop",
    "images": { "original": "pages/home-desktop/original.png", "annotated": "pages/home-desktop/annotated.png" },
    "context": { "url": "http://localhost:5173/", "viewport": { "w": 1440, "h": 900 }, "device": "desktop" },
    "items": [
      { "n": 1, "kind": "region", "rect": { "x": 838, "y": 86, "w": 277, "h": 98 },
        "comment": "Churn going up is bad news: show this delta in red, not green.",
        "crop": "pages/home-desktop/items/1.png", "screenText": "Churn\n2.3%\n+0.4%" },
      { "n": 6, "kind": "move", "from": { "x": 1077, "y": 27, "w": 126, "h": 36 }, "to": { "x": 380, "y": 30, "w": 126, "h": 36 },
        "comment": "Move the date filter next to the title." }
    ]
  }]
}
```

Coordinates are pixels of the page image; web pages also carry their URL and the device they were taken on. The full format is in [docs/FEEDBACK.md](docs/FEEDBACK.md).

## Install

Windows 10 or 11.

**One line in PowerShell (recommended).**

```powershell
irm https://github.com/rogeriojunior31/editStudio/releases/latest/download/install.ps1 | iex
```

It downloads the latest installer, checks its SHA-256 and installs it silently, as below; `editstudio` works in that terminal right away. To pick a version or folder, set `$env:EDITSTUDIO_VERSION` or `$env:EDITSTUDIO_DIR` first. Like any script piped from the web, you can [read it first](scripts/get.ps1).

**Installer.** Download `editStudio-<version>-windows-x64-setup.exe` from [Releases](../../releases/latest) and run it. No admin rights needed. It installs the review app and the `editstudio` command for your user, puts the command on your PATH, installs the agent skill for Claude Code, Codex and Antigravity, adds the [MCP server](#other-agents-mcp) to the other agents you have installed and adds editStudio to the Start menu. Uninstall it from *Settings → Apps*, which undoes all of that. Then, in a new terminal: `editstudio doctor`.

The executables are **not signed yet**: signing through SignPath Foundation has been requested and is not in place (see the [code signing policy](#code-signing-policy)). Until it is, Windows SmartScreen may warn before the first run (*More info → Run anyway*). The `.sha256` file beside each download lets you check it, and the one-line install checks it for you.

**Scoop.**

```powershell
scoop bucket add editstudio https://github.com/rogeriojunior31/editStudio
scoop install editstudio
```

Updates come with `scoop update editstudio`. The agent skill is installed too; PATH is Scoop's own shim.

**Cargo.** Builds from source, needs Rust:

```powershell
cargo install editstudio editstudio-app
editstudio setup --no-path
```

`editstudio-app` is the review window; it lands beside `editstudio` in Cargo's bin folder, where the command finds it. `setup` installs the agent skill.

**Portable.** `editStudio-<version>-windows-x64.zip` has the same files: unzip it and run `powershell -ExecutionPolicy Bypass -File install.ps1`, or put the folder anywhere and run `editstudio setup` from it.

**From source**, with [Rust](https://rustup.rs) and [Node.js](https://nodejs.org), in a clone of this repository:

```powershell
scripts\install.ps1
```

This installs:
- the `editstudio` command;
- the review app beside it;
- the agent skill for Claude Code (`~/.claude/skills/editstudio`), and in the [Agent Skills](https://agentskills.io) user folder `~/.agents/skills`, which Codex and Antigravity (CLI and desktop app) read, when one of them is installed.

> **Codex:** since 0.176 Codex shows its model only the names of skills, so it rarely uses one on its own. `editstudio setup` asks whether to show it their descriptions (`omit_skill_descriptions = false` under `[features]` in `~/.codex/config.toml`; it applies to all your skills). Run `editstudio setup --codex-skill-descriptions` to do it without asking, or mention `$editstudio` in your prompt instead.

Then it runs `editstudio doctor` to check everything. For another agent, use the [MCP server](#other-agents-mcp), copy `skills/editstudio` to wherever it looks for skills, or point it at [docs/AGENT-CLI.md](docs/AGENT-CLI.md).

Or let your agent do it. Paste this into Claude Code, Codex or any agent with a terminal:

```text
Install editStudio from this repository: run scripts\install.ps1, then `editstudio doctor`,
and tell me if anything is missing. When it works, open a review of our app's home page
on mobile and desktop so I can mark it up.
```

### After installing

Nothing to configure by hand. Five checks, most of them once:

1. **Open a new terminal** so it sees the new PATH, and run `editstudio doctor`. It should print `"ok": true`; anything missing is listed under `problems`, with what to do.
2. **Restart your agents** (Claude Code, Codex, Antigravity, Cursor...). They read skills and MCP servers when they start, so one that was already open does not know editStudio yet.
3. **Codex users:** the installer cannot ask the question from the note above, so run `editstudio setup --codex-skill-descriptions` once. Otherwise Codex only uses editStudio when you write `$editstudio`.
4. **Installed an agent later?** Run `editstudio setup` again: it adds the skill and the MCP server to the new one and leaves the rest as it was.
5. **Try it.** Ask your agent something like *"open an editStudio review of the home page on mobile and desktop"*. The first time the review window opens, it downloads the smart select model (about 45 MB); everything else works meanwhile. If SmartScreen warns on the first run, see the note in [Install](#install).

### Updating

`editstudio update` finds out how editStudio was installed and updates it the same way: the installer or the portable zip (it downloads the new release and checks its SHA-256), Scoop (`scoop update editstudio`) or Cargo (`cargo install editstudio --locked`). The new files go in as soon as every editStudio window and command has closed; the log is `%TEMP%\editstudio-update.log`. A copy built from a clone prints its command instead (`git pull`, then `scripts\install.ps1`). `editstudio update --check` only tells whether a new version is out, `editstudio doctor` lists it under `problems`, and the review window offers it in its status bar. Set `EDITSTUDIO_NO_UPDATE_CHECK=1` to never ask GitHub.

## Other agents (MCP)

Agents that use [MCP](https://modelcontextprotocol.io) tools instead of a terminal get the same rounds from `editstudio mcp`, a server built into the command, so there is nothing else to install. Its tools:

| Tool | What it does |
| --- | --- |
| `start_review` | Takes web pages (on several devices, in light or dark) or screenshot files and opens the review window. |
| `wait_for_feedback` | Waits for the person in short calls that stay under tool timeouts. When they finish, returns the feedback with the annotated screenshots and close-ups as images the model sees. |
| `next_round` | Reloads the pages that came from URLs (all, or only the ones the change touched), or swaps in new screenshots, and opens the next round in the same window, with before/after compare. |
| `read_feedback`, `capture_screenshot`, `list_windows`, `check_setup` | Read an earlier round, screenshot a window or monitor, list what can be taken, check the installation. |

While the server runs, the window shows the agent as waiting, even between calls. If the client closes, the window shows it as disconnected and the person's work stays saved.

`editstudio setup` (which the installer, Scoop and the one-line install run) adds it for you to the clients installed for your user: Claude Desktop, VS Code (and Insiders), Cursor, Windsurf, Codex, Cline, Roo Code and Kilo Code (in VS Code, Cursor, Windsurf or VSCodium), Antigravity, Qwen Code, Kiro, Amazon Q, LM Studio and Amp. It only touches the `editstudio` entry, keeps everything else in the file, leaves an `editstudio` entry that runs something else alone, and `editstudio setup --remove` takes it out again. Restart the client afterwards; `editstudio doctor` lists where it is registered, and `--no-mcp` skips this step.

To add it by hand:

| Client | Configuration |
| --- | --- |
| Claude Code | `claude mcp add editstudio -- editstudio mcp` (or use the skill the installer adds) |
| Claude Desktop | `%APPDATA%\Claude\claude_desktop_config.json`: `"mcpServers": { "editstudio": { "command": "editstudio", "args": ["mcp"] } }` |
| Cursor | `~/.cursor/mcp.json`: the same `mcpServers` entry |
| VS Code | `%APPDATA%\Code\User\mcp.json`, or `.vscode/mcp.json` in a project: `"servers": { "editstudio": { "type": "stdio", "command": "editstudio", "args": ["mcp"] } }` |
| Codex | `~/.codex/config.toml`: `[mcp_servers.editstudio]` with `command = "editstudio"` and `args = ["mcp"]` |

If the client does not find `editstudio`, restart it after installing so it sees the new PATH, or give the full path to `editstudio.exe`.

## For developers

| Path | What it is |
| --- | --- |
| [`crates/editstudio-core`](crates/editstudio-core) | The engine, with no UI: region detection, notes, layout moves, pages, projects, feedback export, sprite sheets |
| [`crates/editstudio-cli`](crates/editstudio-cli) | The `editstudio` command agents run, and web capture over CDP and WebDriver BiDi |
| [`crates/editstudio-segment`](crates/editstudio-segment) | Smart select: MobileSAM run locally with ONNX Runtime (downloaded on first use) |
| [`crates/editstudio-ocr`](crates/editstudio-ocr) | The text in marked areas, read with Windows' own offline OCR |
| [`app`](app) | The review app: Tauri 2, React and TypeScript |
| [`skills/editstudio`](skills/editstudio) | The agent skill that runs review rounds |

Building another review UI? Follow [docs/UI-PROTOCOL.md](docs/UI-PROTOCOL.md).

```sh
cargo fmt --all             # formatting (CI checks it, rustfmt.toml)
cargo test --workspace      # engine, CLI (web tests run when a browser is installed) and app backend
cd app && npm run dev:app
scripts\package.ps1         # the installer and the portable zip, in dist\
```

Pushing a tag such as `v0.2.0` (the version in `Cargo.toml`) builds the installer and the zip on GitHub Actions, publishes the release and, with a `CARGO_REGISTRY_TOKEN` secret, the crates. Commit the `bucket\editstudio.json` that `package.ps1` updates so Scoop sees the new version.

## Code signing policy

> **Status:** not signed yet. The project has applied to SignPath Foundation; until it is approved, releases ship unsigned. Once signing is in place, every release from then on is signed as described below.

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

- **What will be signed:** only the Windows release files (`editstudio.exe`, `editstudio-app.exe`, the installer and the portable zip's programs), built by this repository's [release workflow](.github/workflows/release.yml) from a tagged commit of this repository. Nothing built elsewhere will be signed.
- **Committers and reviewers:** the [maintainers](https://github.com/rogeriojunior31/editStudio/graphs/contributors) of this repository. Every change from someone else is reviewed by a maintainer before it is merged.
- **Approvers:** the repository owner approves each signing request for a release.
- **Accounts:** everyone with write access uses multi-factor authentication on GitHub.

### Privacy

editStudio sends nothing about you, your screenshots or your feedback anywhere: reviews stay on your computer, where your agent reads them. It connects to the network only to:

- check [this repository's releases](https://github.com/rogeriojunior31/editStudio/releases) for a newer version (`editstudio update`, `doctor` and the review window; set `EDITSTUDIO_NO_UPDATE_CHECK=1` to turn it off), and download it when you ask it to update;
- download the smart select model (about 45 MB) from [Hugging Face](https://huggingface.co/Acly/MobileSAM) the first time the review window opens;
- load the web pages you or your agent ask it to capture (`capture --url`, `new`/`add` with a URL).

## Credits

editStudio was inspired by [EditHere](https://github.com/Inginnng/EditHere) by Inginnng. editStudio is an independent project, not affiliated with or endorsed by EditHere.

Smart select uses [MobileSAM](https://github.com/ChaoningZhang/MobileSAM) (Apache-2.0), exported to ONNX by [Acly](https://huggingface.co/Acly/MobileSAM) (MIT), built on Segment Anything by Meta AI. See [NOTICE](NOTICE).

## License

[MIT](LICENSE)
