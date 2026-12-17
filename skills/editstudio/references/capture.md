# Capturing pages

The screenshots decide how well the person's marks map back to code: take them
from the **running app**, in the state under review. A mockup or image the user
hands you is used as it is (`--page <id>=<file>`), at its own size.

## Which pages

- **One screen to fix**: that page, plus the state the request is about (an
  open menu, an error message). Nothing else.
- **The app or the project**: read the router, navigation and entry points and
  take every reachable route. Add the states that matter for the request:
  dialogs and drawers, empty and error states, light and dark, mobile.
- A route behind a sign-in: see [Sign-in](#sign-in). One that needs data or a
  backend you cannot reach: take the rest and tell the person which are missing.

Page ids come from the route or screen (`home`, `settings`, `checkout-step-2`)
and stay the same across rounds: the person compares each page with the version
they reviewed by its id.

## Web pages

Pass the URL as the page, to `new` (`--page <id>=<url>`) or `add <project> <url>
--id <id>`. editStudio loads it in a headless browser (Firefox, or Edge/Chrome),
scrolls through it so lazy content loads, takes it whole and stores its URL,
title, viewport and pixel ratio. A local dev server, `file://` URLs and
`localhost` all work.

| Need | Option |
| --- | --- |
| Window size | `--viewport 1440x900` (CSS pixels; default `1280x800`) |
| Only the first screen | `--viewport-only` |
| Sharp, HiDPI-like | `--scale 2` |
| Responsive review | `--devices mobile,tablet,desktop` (or `WxH`): one page per device, ids `<id>-mobile`, `<id>-desktop` |
| Light or dark | `--theme light` or `--theme dark` (`prefers-color-scheme`) |
| A state behind an interaction | `--do click:<selector>`, `--do hover:<selector>`, `--do wait:<ms>`, `--do eval:<javascript>`, in order (repeat `--do`) |
| Late fonts or animations | `--wait <ms>` after load (default 500) |
| A specific browser | `--browser <path or name>` |

Options apply to every `--page` of that command: run `add` per page when pages
need different options. A standalone PNG of a page: `capture --url <url>
--output <png>`.

### Sign-in

A page that comes out as a sign-in screen needs the person:

1. Tell them a browser window will open for them to sign in and close (ticking
   "keep me signed in" where offered).
2. Run `editstudio login <sign-in url>`; it returns when they close the window.
3. Take the page again (`add <project> <url> --id <id> --replace`).

Captures with that browser are signed in from then on. editStudio uses its own
browser profile; the person's everyday profile is never touched.
`login --forget` deletes the kept sign-ins.

## Desktop apps, games, anything on screen

`editstudio windows` lists monitors (with their `scale`) and windows (`id`,
`title`, `app`). Then:

```sh
editstudio capture --window "<id, or part of the title or app name>" --output .editstudio/shots/<id>.png
editstudio capture --monitor 2 --output .editstudio/shots/<id>.png
```

`--crop X,Y,W,H` keeps part of it. The response's `pixelRatio` goes to
`--pixel-ratio` on `new`/`add`. The window must be unobstructed, past its
splash or loading screen, on the view under review. Add `--context
'{"screen": "...", "route": "..."}'` on `add` when it helps you map the page
back to code.

## Sprites and animations

A sprite sheet: `--page <id>=<sheet.png> --grid <frame W>x<frame H>`, one
animation per row (`--clips "idle,walk"` names them, `--fps` sets the speed). A
`.gif` is an animation by itself. The person plays it frame by frame; their
items carry the `frame` they are on.

## Later rounds

- URL pages: `editstudio recapture <project> --page <id> ...` loads them again
  the way they were taken (same viewport, theme, scale and steps), in one
  browser start. Without `--page`, every URL page.
- Other pages: capture again, then `add <project> <png> --id <id> --replace`.
- A new route: `add` without `--replace` (`--after <id>` to place it). A route
  that is gone: `remove <project> <id>`.
- A page the person removed from the review (`removed: true` in `status`,
  `removedPages` in the feedback) stays out: `recapture` skips it, and
  `add --replace` would put it back, so replace it only when the person asks.

Replacing keeps the version last reviewed, with its notes, for the person to
compare. `recapture` lists pages that failed to load in `failed`; they keep
their old screenshot.

## Look before handing over

For every page's `image` (in the `new`, `add`, `status` and `recapture`
responses):

1. It shows the intended route, state, theme and viewport.
2. No spinner, skeleton, unloaded font, cookie banner, dev overlay or OS popup.
3. It reflects your latest code (a stale dev server shows old code).
4. A page too tall for one image was cut at the bottom: its capture details
   (`captures[].capture` in `new`, `capture` in `add`) carry `truncated`.
