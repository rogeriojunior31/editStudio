# Options to choose from

When the person asks for options, alternatives or variants of a design ("show
me a few headers", "try two layouts"), each option is a **prototype** built in
its own git worktree, and all of them go into **one** review where the person
compares them side by side and picks one. Your working tree stays as it was
until they have picked: you apply only the chosen option, once.

The person's disk stays clean: every worktree and branch you make here is
removed as soon as its option is decided (step 5).

## 1. Build each option in a worktree

From the repo root, per option (2 to 4 options; ids like `header-centered`,
`header-pill`):

```sh
git worktree add .editstudio/worktrees/<option-id> -b editstudio/<option-id>
```

`.editstudio/` is already out of git (SKILL.md step 3), so the worktrees are
too. Each starts from `HEAD`: when the option builds on uncommitted work, copy
it in first with `git diff HEAD | git -C .editstudio/worktrees/<option-id> apply`
(plus any new files it needs).

- Change only what the options are about; everything else stays identical, so
  the person compares the decision and nothing else.
- Dependencies: link the main checkout's (`node_modules`, a virtualenv) into the
  worktree instead of installing them again.
- Run each option on its own: a dev server per worktree on its own port, or
  `file:///` URLs into the worktree for static pages.

Done when every option runs and shows the change.

## 2. One review with every option

Name the decision with `--choice`; every page of `new` is then an option of it:

```sh
editstudio new .editstudio/<review-name> --title "<title>" --choice "Header layout" \
  --page header-centered=http://localhost:5174/ --page header-pill=http://localhost:5175/
```

Options next to pages already in a review: `add <project> <url> --id <option-id>
--choice "<decision>"` (pages with the same choice name are options of one
decision; `--after <id>` places them). Through MCP: `start_review` with
`choice`.

Look at each option's `image` as in SKILL.md step 3, then review (step 4).
Tell the person the options are side by side under **Compare all** and that
they pick one with **Choose this option**; comments on an option are changes
to it.

## 3. Read the choice

The feedback's `choices` lists each decision with `options` and `chosen`
(`{id, title}`, or `null`). The review response has `choices` with the chosen
id too.

- `chosen` set: that option wins. Items on it are changes to make on top.
- `chosen` null: none fits. The notes on the options say why; build new
  options from them (back to step 1) or ask the person.
- An option in `removedPages`: the person dropped it.

## 4. Apply the chosen option

In the chosen worktree, stage everything and carry the diff over to the main
working tree, uncommitted like any change under review:

```sh
git -C .editstudio/worktrees/<chosen-id> add -A
git -C .editstudio/worktrees/<chosen-id> diff --cached HEAD | git apply
```

Then make the items on the chosen option (references/fixing.md). In the
project, the options give way to the real page: `editstudio remove <project>
<option-id>` for each option, and `add` the page from the main app. The next
round (step 8) shows the result.

## 5. Remove the worktrees at once

As soon as the feedback is read, for every option that lost or was dropped,
and for the chosen one right after its diff is applied:

```sh
git worktree remove --force .editstudio/worktrees/<option-id>
git branch -D editstudio/<option-id>
```

Stop the dev servers you started for them. Done when `git worktree list` shows
no `.editstudio/worktrees/` entry and `git branch --list "editstudio/*"` is
empty. A cancelled round keeps the worktrees for the next try: say so, and
remove them when the person drops the idea.
