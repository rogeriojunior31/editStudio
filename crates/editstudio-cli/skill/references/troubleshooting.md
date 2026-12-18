# Troubleshooting

Every command prints one JSON object. On failure: `"ok": false` and
`error.code`, with `error.message` for the person and sometimes more fields
(`usage`, `pages`, `windows`, `issues`).

## Error codes

| Exit | `error.code` | What to do |
| --- | --- | --- |
| 2 | `invalid_arguments` | Fix the command: `usage` shows the right form; `pages` or `windows` list the valid choices |
| 2 | `not_found` | No such page, note, window or monitor: check `status <project>` or `windows` |
| 3 | `ui_unavailable` | The review app is not installed or would not start. Tell the person to install editStudio (its README), then rerun. With their OK, rerun with `--no-launch` and ask them to open the project folder in editStudio |
| 3 | `capture_unavailable` | No screen capture here (sandbox, locked or remote session): see [Sandboxes](#sandboxes) |
| 3 | `browser_not_found` | No Firefox, Edge or Chrome found: pass `--browser <path>` or capture the page another way |
| 3 | `page_failed` | The page did not load. The message says why: a browser that gave no answer while starting (run the command once more), or a page that failed (is the dev server running, is the URL right?). With `recapture`, `failed` lists the pages that did not load |
| 4 | `busy` | Another agent is waiting on this project. Tell the person; use another review name only if they say so |
| 4 | `no_open_session` | `wait` found nothing to wait on: start the round with `review` |
| 5 | `output_exists` | Every round needs a new `--output`: use the next round number |
| 5 | `project_not_found`, `invalid_project` | Wrong folder, or not an editStudio project: `new` creates one |
| 5 | `project_locked`, `conflict` | The window was saving at the same moment: run the same command again |
| 5 | `io_error` | A file problem: read `message` (missing image, no permission, disk) |
| 6 | `cancelled` | The person cancelled: there is no feedback. Report it and wait for them |
| 7 | `timeout` | Nobody finished in time (`--timeout`, 1800 s by default): no feedback. Report it and wait for the person |
| 9 | `not_exportable` | `issues` lists what is unfinished (`reason`, `pageId`, `noteId`) |

After `cancelled` or `timeout`, the next round starts only when the person asks.

## Waiting

- `review` waits until the person clicks Finish or Cancel. Run it in the
  background and end your turn; you are notified when it exits.
- When your tool call times out, or you were restarted, run
  `editstudio wait <project>`: it keeps waiting on the open round, or returns
  its result if the person already finished. A new `review` replaces a round
  whose waiter is gone.
- While you wait, the window shows the agent as waiting; when no one waits, it
  shows the agent as disconnected and the person's work stays saved.
- One review window per project: a new round reuses the open window
  (`alreadyOpen: true`), which comes forward.

## Sandboxes

`review`, `open`, `capture`, `windows` and `login` need the person's desktop
session; `capture --url`, `new`/`add` with URLs, `status` and reading feedback
work anywhere a browser runs. In a sandboxed shell (Codex and the like), run
the desktop commands through the host's approved escalation (for example
`require_escalated`) from the first call, rather than letting them fail inside
the sandbox.

## Checking the installation

`editstudio doctor` reports the version, the review app (`ui`), the browser for
web pages, screen capture, the skill and MCP registrations, and `problems`.
When a problem says a newer editStudio is out, tell the person and offer to run
`editstudio update` (or the command the problem names) after the round: the
update waits for every editStudio window to close.
When a problem says Codex lists skills by name only, ask the person before
running `editstudio setup --codex-skill-descriptions`: it changes their Codex
config for all their skills.
`editstudio --version` prints the version alone.
