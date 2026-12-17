// Every string the UI shows. Add a language by adding a catalog with the same keys.
const en = {
  "app.open": "Open review project",
  "app.openHint": "Agents open projects here with `editstudio review`. You can also open a project folder yourself.",
  "app.loading": "Opening project…",
  "app.openFailed": "Could not open the project",
  "tool.region": "Select region",
  "tool.point": "Point",
  "tool.box": "Box",
  "tool.move": "Move block",
  "tool.regionHint": "Click a region to comment · Wheel: bigger or smaller region · Drag around something to select just it (Alt: exact box)",
  "tool.pointHint": "Click to drop a point",
  "tool.boxHint": "Drag to draw a box",
  "tool.moveHint": "Drag a block to move it · Drag a handle to resize · Wheel: bigger or smaller block",
  "pages.title": "Pages",
  "notes.title": "Notes",
  "notes.empty": "No notes on this page yet. Click on the screenshot to add one.",
  "notes.pageNote": "Page note",
  "notes.reviewNote": "Review note",
  "notes.review": "Whole review",
  "notes.reviewEmpty": "Comments that apply to every page.",
  "notes.placeholder": "What should change here?",
  "notes.movePlaceholder": "Optional: anything else about this move?",
  "notes.save": "Save",
  "notes.cancel": "Discard",
  "notes.delete": "Delete note",
  "notes.moveLabel": "Moved block",
  "notes.childOf": "Part of move {n}",
  "notes.unconfirmed": "Part of move {n}?",
  "kind.point": "Point",
  "kind.region": "Region",
  "kind.page": "Whole page",
  "kind.move": "Move",
  "parent.question": "This box overlaps moved block {n}. Is it part of that block?",
  "parent.child": "Part of the block",
  "parent.standalone": "Separate",
  "session.waiting": "Agent waiting",
  "session.gone": "Agent disconnected",
  "session.goneHint": "Your work is saved. The agent will pick it up when it reconnects.",
  "session.submitted": "Sent to agent",
  "session.cancelled": "Review cancelled",
  "session.expired": "Agent stopped waiting",
  "session.none": "No agent waiting",
  "action.finish": "Finish & send to AI",
  "action.cancel": "Cancel review",
  "action.sending": "Sending…",
  "action.cancelConfirm": "Cancel this review? The agent will get no feedback from this round.",
  "action.undo": "Undo",
  "action.redo": "Redo",
  "action.fit": "Fit to window",
  "finish.noSession": "No agent is waiting for this project.",
  "finish.issues": "Before sending, resolve:",
  "finish.sent": "Feedback sent. The agent has it.",
  "finish.close": "Close window",
  "issue.empty_comment": "Note {n} on {page} has no comment.",
  "issue.comment_too_long": "Note {n} on {page} is too long.",
  "issue.unconfirmed_parent": "Note {n} on {page}: say whether it is part of the moved block.",
  "issue.empty_review_note": "A review note is empty.",
  "issue.review_note_too_long": "A review note is too long.",
  "issue.other": "{page}: {reason}",
  "smart.starting": "Smart select: starting…",
  "smart.downloading": "Smart select: downloading model {p}%",
  "smart.ready": "Smart select: on",
  "smart.unavailable": "Smart select: off (detected regions only)",
  "status.saved": "Saved",
  "status.reloaded": "The agent updated this project; undo starts again from here.",
  "status.zoom": "{z}%",
} as const;

export type Key = keyof typeof en;

const catalogs: Record<string, Record<Key, string>> = { en };

let current: Record<Key, string> = en;

export function setLanguage(lang: string) {
  current = catalogs[lang.split("-")[0]] ?? en;
}

export function t(key: Key, vars: Record<string, string | number> = {}): string {
  return current[key].replace(/\{(\w+)\}/g, (_, k) => String(vars[k] ?? ""));
}
