# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Stack

Tauri 2 desktop app: React + TypeScript frontend (WebView2 on Windows), Rust
backend that calls `editstudio-core` directly. Windows first; macOS/Linux later.

## Users

Developers who build with AI coding agents (Claude Code, Codex and similar).
They ask the agent to change a UI, then review the result visually: the agent
sends screenshots, the developer marks them up, the agent applies the feedback.
They know keyboard shortcuts and technical terms; they want speed, not guidance.

## Product Purpose

editStudio turns "look at this and fix it" into precise, structured feedback an
agent can act on. The agent captures real screenshots and opens a review; the
person points at things, boxes areas, picks detected regions, drags or resizes
blocks to where they should be, and writes short comments; then finishes and the
agent receives numbered items with exact pixel coordinates, an annotated image and
close-ups. Success: one review round replaces a long back-and-forth of describing
positions in text, and the agent gets it right the first time.

## Positioning

Feedback is spatial and machine-exact, not prose: every item carries pixel
coordinates on the real screenshot, regions are picked from what the engine
detects in the image, and layout changes are expressed by moving the actual
pixels (a "move" is itself the request). The review is a hand-off contract with a
waiting agent (session, Finish/Cancel), not a standalone annotation tool.

## Operating Context

- Opened by the agent: `editstudio review <project>` launches the UI with the
  project folder as argument and waits; the person finishes or cancels in the UI.
  Also opened by the person (`editstudio open`) to continue work.
- A project holds up to 64 pages (screenshots), each with notes and layout edits.
  Rounds repeat: the agent replaces changed pages and opens a new review.
- The agent may edit the project while the UI is open; saves use revisions and
  must handle conflicts (see `docs/UI-PROTOCOL.md`).
- Screenshots may be HiDPI (`pixelRatio`) and up to 32 million pixels.

## Capabilities and Constraints

- Note kinds: point, box (region), detected region (hover shows the smallest
  region under the pointer, the wheel steps to enclosing ones), whole page, whole
  review; moving and resizing blocks; undo/redo.
- Boxes that half-overlap a moved block need the person to confirm ownership
  before Finish.
- Finish is refused while issues remain (empty comment, unanswered ownership);
  each issue names its page and note.
- Terminology: page, note, item number `n`, region, block, move, review, round,
  Finish ("return to AI"), Cancel.
- UI text in English, kept in a translation catalog so other languages can be
  added without touching screens.

## Brand Commitments

Working name "editStudio". A port of the EditHere engine made with its author's
permission; not affiliated with EditHere, and does not reuse its UI or branding.

## Design References

Chosen by the user (2026-12-16) after rejecting metaphor-led directions as
"website design, not a platform": the review UI sits alongside **Linear /
Raycast** (dark, dense, keyboard-first, fine detail, little colour), **Figma**
(central canvas, compact tool bar, numbered comment pins on the image) and
**VS Code / Cursor** (side bar, panels, status bar). Dark theme. Their craft
level is the bar; the conventional app layout is the commitment.

## Evidence on Hand

No users, testimonials or metrics yet. Engine, CLI, feedback format and agent
skill exist in this repo (`docs/`).

## Product Principles

- The screenshot is the interface: chrome stays out of the way of the image.
- Every mark becomes an exact, numbered instruction the agent can act on.
- Never lose the person's work: saves are atomic, conflicts are explicit.
- Keyboard-fast for developers; the mouse does the spatial work.
- The person owns Finish and Cancel; the UI always shows whether an agent is
  waiting.
