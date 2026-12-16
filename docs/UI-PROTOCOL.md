# Review UI protocol

Any UI (desktop, web, terminal) can serve agents by following this contract. It
works through files in the project folder, so the UI and the CLI never need to
talk to each other directly.

## Launch

The agent runs `editstudio review <project> --output <folder> --ui <your-exe>`.
The CLI writes `<project>/session.json` with `"status": "open"`, then starts
`<your-exe> <absolute-project-folder>`.

```json
{
  "id": "8f0c…",
  "status": "open",
  "output": "C:/work/.editstudio/round-1",
  "createdAt": "2026-12-16T12:00:00.000Z",
  "updatedAt": "2026-12-16T12:00:00.000Z"
}
```

## While the person reviews

- Load the project with `editstudio_core::load_project` and edit `Review` / `Page`
  values through the engine (`Page::set_layout`, `Page::remove_note`,
  `follow::classify_parent`, `CandidatePicker`, layout functions).
- Save whenever you like with `save_project`. Saving never submits.
- If a box note half-overlaps a moved block (`classify_parent` returns
  `ParentState::Unknown`), ask the person whether it belongs to the block: the
  review cannot be submitted until they answer.
- Show a clear **Finish and return to AI** action when `session.json` is `open`.

## Finish or cancel

- **Finish:** call `session::submit_review(project, &review)`. It refuses an
  incomplete review with `SessionError::NotExportable` (each issue names the page
  and note to fix: show them to the person). On success it saves the project,
  writes the feedback bundle into `output` (images first, `feedback.json` last)
  and then sets the status to `submitted`.
- **Cancel:** call `session::cancel_session(project)`.
- Non-Rust UIs can run `editstudio submit <project>` (after saving the project) or
  `editstudio cancel <project>` instead.

## Status values

| Status | Meaning for the UI |
| --- | --- |
| `open` | An agent is waiting. Offer Finish / Cancel. |
| `submitted` | Done; the agent has the feedback. |
| `cancelled` | Done; no feedback. |
| `expired` | The agent stopped waiting (timeout). Submitting is refused; keep the person's work saved and tell them. |

Only the UI writes `submitted`/`cancelled`, and only the waiting CLI writes
`expired`. `session.json` is replaced atomically (write + rename), so polling it is
safe.
