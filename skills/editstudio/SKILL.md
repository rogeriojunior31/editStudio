---
name: editstudio
description: Visual review rounds with editStudio. The person marks up real screenshots (points, regions, arrows, moved blocks) and you change the code from their feedback. Use when the user wants to review, annotate or mark up pages, screens or UI before or after you change them, or hands you an editstudio feedback folder. Not for changes with nothing to look at (logic, data, tests) or automated screenshot tests.
---

# editStudio review rounds

A **round**: you capture real screenshots, the person marks them up in the
editStudio window, you read their feedback and fix the source. Rounds repeat on
the same project until the person **approves**. Everything goes through the
`editstudio` CLI. Every command prints one JSON object, `{"ok": true, ...}` or
`{"ok": false, "error": {"code", "message"}}`; `editstudio <command> --help` has
every option.

The person owns the feedback. They mark up and click Finish or Cancel; your part
is capturing, waiting and fixing. `note`, `move`, `submit` and `cancel` are the
review window's commands, there for the window and for tests.

Handed a feedback folder or `feedback.json` directly? Run step 1, then set up
its project before changing any code (so the next round compares before and
after): see [Feedback without a project](references/feedback.md#feedback-without-a-project).
Then go to step 6.

| Read | When |
| --- | --- |
| [references/options.md](references/options.md) | The person asks for options, alternatives or variants to choose from: a prototype per option in a git worktree, one review to pick |
| [references/capture.md](references/capture.md) | Choosing pages and states; devices, themes, menus and dialogs, sign-in, desktop windows, sprites |
| [references/feedback.md](references/feedback.md) | Before reading your first `feedback.json`: item kinds, coordinates, moves |
| [references/fixing.md](references/fixing.md) | Before changing code from feedback: local or shared, moves into layout, which pages to refresh |
| [references/troubleshooting.md](references/troubleshooting.md) | Any `ok: false`, a timeout, a sandboxed shell, a lost wait |

## Steps

1. **Check the setup.** Run `editstudio doctor`. If the command is missing, tell
   the person to install editStudio (its README) and stop. Blocking `problems`:
   no review app, no screen capture (for desktop pages), no browser (for web
   pages). Everything else is informational: an outdated skill, MCP
   registrations (including ones that run another editstudio install). Mention
   an outdated skill to the person once (`editstudio setup` updates it) and go on. Done when it
   answers and nothing blocks this review.

2. **Scope the pages.** A fix to one screen: that page, in the state it is
   about. A review of the app or the project: every reachable route (router,
   navigation, entry points) plus the states that matter. Give each page a
   stable id from its route or screen: `home`, `settings`, `checkout-step-2`
   (`[A-Za-z0-9._-]`). See references/capture.md. Asked for options to choose
   between? Build them as prototypes first: references/options.md. Done when
   you have a list of page ids, each with the URL or window to take and the
   state to show.

3. **Create the project** in `.editstudio/<review-name>/`, from the running app:
   its dev server (start it if needed), or `file:///` URLs for static pages. In
   a git repo, keep `.editstudio/` out of git first: when
   `git check-ignore -q .editstudio/` (with the slash) fails, add the line
   `.editstudio/` to `.git/info/exclude` (local to this clone; the team's
   `.gitignore` stays as it is).
   - Web pages: pass the URL as the page; editStudio loads it whole in a
     headless browser and records its URL, title and pixel ratio:
     `editstudio new .editstudio/<review-name> --title "<title>" --page home=http://localhost:5173/ --page pricing=http://localhost:5173/pricing`
     One screen size: `--viewport 1440x900` (ids stay `home`, `pricing`);
     several: `--devices mobile,desktop` (one page per device).
   - Anything else: `editstudio capture --window "<title>" --output <png>`, then
     `--page <id>=<png>` with `--pixel-ratio <r>`.

   Then **look** at every page's `image` (the response lists them): the
   intended route, state, theme and viewport, with no spinner, skeleton,
   unloaded font, cookie banner or popup in the way. Retake a page that fails
   with `add <project> <url-or-png> --id <id> --replace`. Done when every page
   in scope passes that look.

4. **Review.** Tell the person the editStudio window is opening on their
   screen, which pages it shows and what to look at. Then start
   `editstudio review .editstudio/<review-name> --output .editstudio/<review-name>-round-<N>`
   with a new `--output` every round (N = 1, 2, ...), **in the background** when
   your shell wakes you when it exits (Claude Code: `run_in_background`), and
   end your turn or do other work. When ending your turn would end your work
   (you run as a subagent or a one-shot task), or otherwise, run it in the foreground with your
   longest tool timeout and, each time that runs out,
   `editstudio wait .editstudio/<review-name>`. Done when the response has
   `"status": "submitted"`, or an error (references/troubleshooting.md).
   `cancelled` or `timeout`: there is no feedback. Tell the person, say that
   your changes so far stay uncommitted and the project stays for a later
   round, and wait for them to ask for the next one.

5. **Approved?** A submitted round with no items on any page and no top-level
   notes is an approval: go to step 9.

6. **Read the feedback** (`feedback` in the response): references/feedback.md
   has the format. Per page, look at `images.annotated` first, then at each
   item's `crop`. Done when every item `n` on every page, and every top-level
   note, is mapped to the element and the source file it concerns.

7. **Fix** following references/fixing.md: scope each item (local or shared),
   build moves with the codebase's layout, keep the person's exact values, ask
   one targeted question about an ambiguous item after doing the clear ones.
   Then refresh the **affected pages** (items you changed plus pages using a
   shared component or token you edited) and look at the new screenshots. Leave
   the changes uncommitted: the person approves them in the next round. Done
   when each item is implemented and seen in a new screenshot, or reported to
   the person with the reason it was not.

   After fixing a feedback folder you were handed (no round of yours), tell
   the person what changed, put any open question in the same message, and
   offer a review round to check it; start it when they say so.

8. **Next round.** Tell the person which items are done, which are not and why,
   and which pages were refreshed (shared changes included). Then go back to
   step 4 with a new `--output`. Once the person asked you for a review, your
   rounds go on without asking again. An open question about an ambiguous item goes in
   that message too; the round still starts, and the person answers in the
   chat or by marking it up.

9. **Wrap up** once the person approves: a round with no items, or they say the
   result is right.
   - Commit now, when the repo's workflow or the person calls for commits: the
     source changes of all rounds, in the repo's commit style and granularity
     (a change is finished when the person approves it, so "commit each
     finished change" means now, not during the rounds).
     `.editstudio/` stays out of every commit.
   - Then ask whether to delete the review folders (`.editstudio/<review-name>`
     and its `-round-<N>` folders), saying how much space they take
     (`du -sh`, or the folder size). Delete
     them only on a yes, once the editStudio window is closed; otherwise they
     stay for a later round.

   Done when the person has approved, the commit (if any) is made, no option
   worktree is left (`git worktree list`), and they have answered about the
   folders.
