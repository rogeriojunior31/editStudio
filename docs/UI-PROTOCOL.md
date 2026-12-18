# Review UI protocol

Any UI (desktop, web, terminal) can serve agents by following this contract. It
works through files in the project folder, so the UI and the CLI never need to
talk to each other directly.

## Launch

The agent runs `editstudio review <project> --output <folder>`; to use your own UI instead of the editStudio app, it adds `--ui <your-exe>` (or the user sets `EDITSTUDIO_UI`).
The CLI writes `<project>/session.json` with `"status": "open"`, then starts
`<your-exe> <absolute-project-folder>`. `editstudio open <project>` starts the UI
the same way with no session (the person just keeps working).

```json
{
  "id": "8f0c…",
  "status": "open",
  "output": "C:/work/.editstudio/round-1",
  "createdAt": "2026-12-16T12:00:00.000Z",
  "updatedAt": "2026-12-16T12:00:00.000Z"
}
```

## Is an agent waiting?

While it waits, the CLI rewrites `<project>/waiter.json` every 2 seconds:

```json
{ "session": "8f0c…", "pid": 4242, "heartbeatAt": "2026-12-16T12:00:04.000Z" }
```

`session::waited_on(project, &session)` is true while that heartbeat is under 15
seconds old. When it is false the agent's process is gone (killed, crashed, its
own tool timed out). Tell the person their work is saved and the AI will pick
it up when it runs `editstudio wait` or a new `review`; a new `review` replaces
an abandoned session. Re-read `session.json` before Finish: the session may
have changed.

## While the person reviews

- Load the project with `editstudio_core::load_project` and edit `Review` / `Page`
  values through the engine (`Page::set_layout`, `Page::move_region`,
  `Page::remove_note`, `follow::classify_parent`, `CandidatePicker`, layout
  functions). Taking a page out of the review sets `Page::removed`
  (`editstudio_cli::rounds::set_removed`): the screenshot stays, the page is
  left out of the feedback (listed in `removedPages`) and of `recapture`, and
  setting it back to false restores it. At least one page stays in. Pages
  with the same `Page::choice` are options of one decision: picking one
  (`editstudio_cli::rounds::set_chosen`) unpicks the others, and export needs a
  pick or a note on an option (`no_option_chosen`). The person may order the
  pages (`rounds::move_page`; the feedback lists them in that order) and give
  one another title (`rounds::rename_page`); a page keeps its id, which the
  agent uses, and `recapture` keeps the title. Hiding private data
  (`Page::hide`, `rounds::hide`) pixelates the screenshot itself, so the saved
  project never holds it, and lists the area in `Page::hidden`.
- Save whenever you like with `save_project`; it returns the new revision: store
  it in `review.revision`. Saving never submits.
- The agent may change the project meanwhile (a page replaced, a note added).
  Saving from an older revision fails with `ProjectError::Conflict` instead of
  erasing that change: reload, reapply the person's edit, save again. For
  one-shot changes `project::update_project` does load, change and save under the
  project lock.
- If a box note half-overlaps a moved block (`classify_parent` returns
  `ParentState::Unknown`), ask the person whether it belongs to the block: the
  review cannot be submitted until they answer.
- `page.pixel_ratio` is screenshot pixels per logical pixel. Show the image at
  `size / pixel_ratio` logical pixels so it looks as it did on screen.
- Show a clear **Finish and return to AI** action when `session.json` is `open`.

## Finish or cancel

- **Finish:** call `session::submit_review(project, &review)`. It refuses an
  incomplete review with `SessionError::NotExportable` (each issue names the page
  and note to fix: show them to the person). On success it saves the project,
  writes the feedback bundle into `output` (images first, `feedback.json` last),
  sets the status to `submitted`, and returns the session and new revision.
- **Cancel:** call `session::cancel_session(project)`.
- Non-Rust UIs can run `editstudio submit <project>` (after saving the project) or
  `editstudio cancel <project>` instead.

## Status values

| Status | Meaning for the UI |
| --- | --- |
| `open` | An agent is waiting (check `waited_on`). Offer Finish / Cancel. |
| `submitted` | Done; the agent has the feedback. |
| `cancelled` | Done; no feedback. |
| `expired` | The agent stopped waiting (timeout, or replaced by a new round). Submitting is refused; keep the person's work saved and tell them. |

## Files and concurrency

Every write of `project.json`, page images, `session.json`, `waiter.json` and
`feedback.json` is atomic (write a temporary file, then rename), retried while
another program briefly holds the file open on Windows. Saves and session
changes run under an OS lock on `.editstudio.lock`, released automatically if
the process dies. Readers never see half a file, so polling is safe.
