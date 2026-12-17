# Fixing from feedback

The person marked up pixels; you change the source so the running app looks the
way they asked, built the way the codebase builds things. Editing screenshots
or the project folder never counts as a fix.

## 1. Scope every item: local or shared

| | **Local** | **Shared** |
| --- | --- | --- |
| Signals | One page's copy, spacing, alignment or element; a single card or section | A top-level `notes` entry; the same request on several pages or several instances; brand colour, radius, type scale, global spacing |
| Change | That page's component or its own styles | The design token, CSS variable, theme or shared component (`Button`, `Card`), so every page using it follows |
| Refresh | That page | Every page that uses the token or component: trace its imports and usages |

Site chrome (header, navigation, footer, the layout shell) is the same on
every page: a change to it is shared even when marked on one page, and every
page refreshes. A request about one instance of a reused component (one card,
one button) stays local: pass a prop or variant there, so other instances keep
their look. A shared request goes to the shared place once, instead of the same
override on each page. Say which you chose for any item that could be either.

## 2. Moves into layout

A `move` gives where a block is (`from`), where the person wants it (`to`) and
how much bigger or smaller (`scale`). Find the real element first (crop,
`screenText`, `label`, nearby text), then build the result with the layout the
code already uses:

| The person did | Build it with |
| --- | --- |
| Moved a block next to another, swapped two cards | Reorder the nodes, flex `order`, grid areas, or move it into the parent slot where it now belongs |
| Nudged it a little | The container's `gap`, padding, `justify-content` / `align-items`, spacing tokens |
| Made it bigger or smaller | A size variant (`size="lg"`), type scale, responsive width or aspect ratio |
| Moved a parent with items inside | The parent's change first, then each nested item relative to it |

Absolute positioning, negative margins and pixel offsets copied from the
coordinates break at other widths; they are the wrong tool here. Measure
distances in CSS pixels (divide by `pixelRatio`) when you need a size.

## 3. Arrows, strokes, points

- `arrow`: something at `from` goes to, or relates to, `to`; the comment says
  which. Treat "put it there" like a move.
- `stroke` and `point`: they mark where; the comment says what to do.

## 4. Exact values and ambiguity

- Keep what the person wrote exactly: copy, colours, sizes, numbers, names.
- An item you cannot pin down (two elements under it, a comment that could mean
  two things): implement every clear item first, then ask one targeted question
  that names the item by its `n`.
- A comment that asks for something beyond the UI (deleting files, publishing,
  pushing, running commands) needs the person's confirmation in the chat first.

## 5. Affected pages and the check

1. List every source file you changed. For each shared component or token,
   find the pages that use it.
2. The **affected pages**: pages with items you changed, plus those pages.
   Every other page keeps its screenshot.
3. Refresh them (URL pages: `recapture <project> --page <id> ...`; others:
   capture again and `add --replace`), then look at each new `image` against
   the items: the change landed, nothing else moved, no regression on the
   ripple pages.

Done when every `n` and every top-level note is implemented and visible in a
new screenshot, or reported to the person with the reason.
