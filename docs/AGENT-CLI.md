# editStudio CLI for agents

`editstudio` lets an agent capture screens, put them in front of a person, wait
for their visual feedback, and read it. Feedback format: [FEEDBACK.md](FEEDBACK.md).
`editstudio <command> --help` lists every option.

## Responses

Every command prints exactly one JSON object to stdout, argument errors
included (`--pretty` indents it). Only `--help` and `--version` print text.

```json
{"ok": true, "command": "review", "status": "submitted", "feedback": "C:/work/.editstudio/round-1/feedback.json", ...}
{"ok": false, "command": "review", "error": {"code": "timeout", "message": "no feedback within 1800 seconds: the session expired"}}
```

| Exit | `error.code` | Meaning |
| --- | --- | --- |
| 0 | | Success |
| 2 | `invalid_arguments` | Bad arguments (`usage` shows the right form), image or id. `pages`/`levels`/`windows` list the valid choices when there are several |
| 2 | `not_found` | No such page, note, window or monitor |
| 2 | `parent_unconfirmed` | A box half over a moved block: pass `--child` or `--standalone` |
| 3 | `ui_unavailable`, `capture_unavailable`, `browser_not_found`, `page_failed` | The review app is not installed or would not start / screen capture failed |
| 4 | `busy`, `no_open_session` | Another session is open and still waited on / there is no open session |
| 5 | `project_not_found`, `invalid_project`, `output_exists`, `io_error` | Project or file problems. Outputs are never overwritten |
| 5 | `project_locked`, `conflict` | Another process held the project for 30 s / changed it underneath (retry the command) |
| 6 | `cancelled` | The person cancelled: there is no feedback |
| 7 | `timeout` | Nobody finished in time: the session expired, there is no feedback |
| 8 | `update_failed` | `update` could not reach the releases, or a download did not match its SHA-256: nothing was installed |
| 9 | `not_exportable` | The review is not ready; `error.issues` lists `{reason, pageId, noteId}` |

## Commands

| Command | What it does |
| --- | --- |
| `capture [--window Q \| --monitor N] [--crop X,Y,W,H] --output F.png` | Screenshot a window (id, or part of its title or app name) or a monitor (default: primary). The response's `pixelRatio` is the screen scale: pass it to `new`/`add`. |
| `capture --url URL [--viewport 1280x800] [--viewport-only] [--scale 1..4] [--theme system\|light\|dark] [--wait MS] [--browser PATH] --output F.png` | A web page (http, https or file URL; localhost dev servers too), loaded in a headless browser (Firefox, or Edge/Chrome/other Chromium) and taken whole, scrolled through so lazy images load. `--scale 2` for a sharp capture. The response's `context` (final URL and title) goes to `add --context`, `pixelRatio` to `--pixel-ratio`. Tall pages are taken in slices and stacked; only pages past the largest page image (32 million pixels: 25000 px tall at 1280x1) are cut (`source.truncated`). Browser: `--browser`, `EDITSTUDIO_BROWSER`, else the person's default browser, else an installed Chromium browser or Firefox; `doctor` shows which (`browser`). |
| `windows` | Monitors and windows `capture` can take. |
| `new <project> --page [ID=]PATH[#TITLE] ... [--title T] [--pixel-ratio R]` | Create a project, pages in order. Ids default to the file name. |
| `add <project> <image> [--id ID] [--title T] [--after ID] [--context JSON] [--pixel-ratio R]` | Add a page. |
| `new ... --choice NAME`, `add ... --choice NAME` | The pages are options of a decision (e.g. "Header layout"; 1-80 characters): the reviewer compares them side by side and picks one, or leaves a note on one saying why none fits (Finish asks for one or the other). The feedback's `choices` and the `review` response's `choices` say which was picked. A replaced option stays an option and is picked again. With `--option NAME` too, the pages are together one option of the choice (the same design on home and pricing): the reviewer compares and picks options, each shown with its pages. |
| `choose <project> <page> [--unpick]` | Pick the page's option (all its pages), as the review window does (for scripts and tests). |
| `new ... --page [ID=]URL`, `add <project> URL [--id ID] [--replace]` | A web page as a page, loaded now with the `capture --url` options: id from the route (`/` is `home`, `/settings/profile` is `settings-profile`), title and `context` from the page, pixel ratio from `--scale`. The response's `capture` says how it was taken. Recapture for the next round with `add <project> URL --id ID --replace`. |
| `... --devices mobile,tablet,desktop,WxH` (`new`, `add`; one for `capture`) | Responsive review: each URL is taken on each device, a page each (`home-mobile`, `home-desktop`, titled "… · mobile"). mobile is 390x844 at 2x, tablet 820x1180 at 2x, desktop 1440x900, WxH at 1x; `--scale` overrides. Chromium also emulates touch and the mobile viewport; Firefox lays out by width. Kept in the context for `recapture`. |
| `... --do STEP` (repeat; `capture --url`, `new`, `add`) | Done on the page, in order, before it is taken: `click:SELECTOR` and `hover:SELECTOR` (real mouse input, after scrolling the element into view), `wait:MS`, `eval:JAVASCRIPT`. For open menus, dialogs, tabs and hover states. Kept in the page's `context.steps`, so `recapture` does them again. A step that fails (no element, script error) fails the capture. |
| `mcp` | Serves the Model Context Protocol over stdin/stdout for MCP clients (see the README's *Other agents* section): `start_review`, `wait_for_feedback`, `next_round`, `read_feedback`, `capture_screenshot`, `list_windows`, `check_setup`. Runs until the client closes stdin; prints nothing but protocol messages. While it runs it keeps the sessions it started waited on. |
| `setup [--remove] [--no-path] [--no-skill] [--no-mcp] [--codex-skill-descriptions \| --no-codex-skill-descriptions]` | Makes the installed folder ready for agents: adds it to the user's PATH (keeping the registry value's type), installs the agent skill in `~/.claude/skills/editstudio`, and in `~/.agents/skills` (the Agent Skills user folder Codex and Antigravity read) when one of them is installed (`skills[]`: `{agent, dir, state}`; `skill` is Claude Code's), and registers `editstudio mcp` with the installed MCP clients (Claude Desktop, VS Code (and Insiders), Cursor, Windsurf, Codex, Cline, Roo Code and Kilo Code (in VS Code, Cursor, Windsurf or VSCodium), Antigravity, Qwen Code, Kiro, Amazon Q, LM Studio and Amp), touching only their `editstudio` entry. `mcp[]`: `{client, file, state}`, state `added`, `updated`, `current`, `removed`, `absent`, `kept: ...` or `skipped: ...` (a config it cannot edit safely, like JSON with comments). Idempotent; the installer runs it, and `--remove` on uninstall. `path.state`: `added`, `already`, `removed`, `absent` or `skipped`; after `added`, new terminals see `editstudio`. `codexSkillDescriptions`: Codex 0.176+ shows its model only skill names; setup asks in a terminal whether to set `omit_skill_descriptions = false` under `[features]` in `~/.codex/config.toml` (the flags answer for it; without a terminal it only adds a `note`): `shown`, `enabled`, `hidden`, `absent` (no Codex) or `skipped: ...`. `doctor` lists `hidden` under `problems`. |
| `login <URL> [--browser PATH]`, `login --forget` | For pages behind a sign-in: opens URL in a normal window of the capture browser, on editStudio's own profile for it, and returns when the person closes the window (`--timeout` seconds, 900). Every later web capture with that browser starts from a copy of that profile, signed in (`source.signedIn`). Tell the person before running it; ask them to tick "keep me signed in" where offered. Their everyday browser profile is never read or changed. `--forget` deletes the kept sign-ins. |
| `recapture <project> [--page ID ...] [--browser PATH] [--wait MS]` | Next round for web pages: loads every page that came from a URL (or the ones named) again, except pages the person removed from the review (naming one with `--page` puts it back), with the window, extent, theme and scale it was taken with, in one browser start. Each is replaced like `add --replace` (the version last reviewed is kept to compare). `failed` lists pages that did not load (they keep their screenshot); `page_failed` when none loaded. |
| `new`/`add ... --grid WxH [--fps N] [--clips "idle,walk"]` | The image is a sprite sheet of WxH frames: each row is an animation (named by `--clips`, else "row 1"...), empty cells are skipped, played at `--fps` (8). A `.gif` is an animation by itself. The person plays it frame by frame; feedback items carry the `frame` they are on. |
| `add <project> <image> --id ID --replace` | Swap a page's screenshot for the next round: its notes and moves are cleared, id/title/position kept. A page the person removed from the review is put back (`restored: true`). The screenshot the person last reviewed, with its notes, is kept as the page's previous round so they can compare (recapturing before they review keeps that one). |
| `remove <project> <id>`, `status <project>` | Remove a page / pages, note counts and session. Every page summary (`new`, `add`, `recapture`, `status`) carries `image`, the page's screenshot in the project, to look at before the review, and `removed: true` on a page the person took out of the review in the window. |
| `detect <image>` | Regions offered for selection. |
| `note add <project> [--page ID] (--at X,Y \| --rect X,Y,W,H \| --region-at X,Y [--level N] \| --arrow X1,Y1,X2,Y2 \| --stroke "X,Y;X,Y;..." \| --whole-page \| --review) --comment T` | Annotate, as the UI does. `--region-at` picks the detected region under the point (`--level 2` the next enclosing one). `--arrow` points from the first spot to the second; `--stroke` is a freehand line. |
| `note list \| edit <id> --comment T \| remove <id>` | Notes with their on-screen numbers `n`. Ids may be shortened to 4+ characters; `review-N` is a review note. Removing a move puts the block back. |
| `note place <project> <id> [--page ID] (--at X,Y \| --rect X,Y,W,H \| --arrow X1,Y1,X2,Y2 \| --stroke "X,Y;...") [--child \| --standalone]` | Put a note somewhere else or reshape it, keeping its words, as the person does by dragging its number or its handles. A note keeps its kind; moves are changed with `move`. A box placed half over a moved block needs `--child` or `--standalone` (`parent_unconfirmed`). A detected region moved by hand loses its `target`. |
| `move <project> [--page ID] (--from X,Y,W,H \| --region-at X,Y) (--to X,Y,W,H \| --by DX,DY [--scale S]) [--comment T]` | Move and/or resize a block. `--from` may be where it is now or where it was in the screenshot. |
| `review <project> --output <new> [--timeout S] [--ui EXE \| --no-launch]` | Start a session, open the UI and **wait** for Finish or Cancel. Replaces an open session whose waiter is gone. The review-wide notes the previous round delivered are taken out of the project when the next round starts (as a replaced page starts without its notes); notes written after that round was sent stay. |
| `wait <project> [--timeout S]` | Keep waiting on the open session, or return its result if already submitted. |
| `open <project> [--ui EXE]` | Open the UI without a session (the person keeps working). `review` and `open` reuse a window already showing the project (`alreadyOpen: true`): it follows the project and comes forward for a new round. |
| `export <project> --output <new>` | Export the saved project as feedback now. |
| `submit`, `cancel <project>` | For UIs: finish or cancel the open session. |
| `doctor` | Version, review UI, installed skill, MCP client registrations (`mcp[]`), screen capture, `update` (as `update --check`), with `problems`. |
| `update [--check]` | Updates editStudio the way it was installed. `install.kind`: `installer`, `portable`, `scoop`, `cargo`, `source` (a clone: never run, `updateWith` is its command) or `unknown`; `latest`, `outdated`, `updateWith`. `state`: `current`, `available` (`--check`), `started` (the update runs once every editStudio window and command has closed; log in `%TEMP%\editstudio-update.log`) or `manual`. Asks GitHub for the latest release; `EDITSTUDIO_NO_UPDATE_CHECK` turns that off. |

Commands that change a project run under its lock, so the agent and the UI never
overwrite each other. `--pixel-ratio` (screenshot pixels per CSS/logical pixel,
2 on most HiDPI screens) travels to the feedback so coordinates can be mapped back.
`--page` may be omitted when the project has one page. `--output` must not
exist: every round gets a new folder, so an old round is never mistaken for the
new one. `--timeout` defaults to 1800 seconds (1–86400). The UI is `--ui <exe>`,
else `EDITSTUDIO_UI`, else the editStudio app installed beside the command
(`scripts/install.ps1`), else `editstudio-app` on PATH; it is started as
`<exe> <project-folder>`. `doctor` reports which one (`ui.source`) and whether the
smart select model is downloaded yet.

## A review round

```sh
editstudio capture --window "My App" --output .editstudio/shots/home.png
editstudio new .editstudio/review --title "Landing" --page home=.editstudio/shots/home.png
editstudio review .editstudio/review --output .editstudio/round-1
```

1. Capture every page in scope; give each a stable id.
2. Run `review` and keep waiting on that same process. If your tool call times
   out, run `wait` on the project rather than a new `review`.
3. On `"status": "submitted"`, read `feedback` and the images beside it, then
   fix the source.
4. Next round: `add --replace` the pages whose screenshots changed, then
   `review` with a new `--output`.

The person owns Finish and Cancel: results exist only after `submitted`, and
`cancelled` or `timeout` carry no feedback.
