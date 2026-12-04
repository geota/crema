# Changelog fragments

A pull request with a user-facing change adds one file here instead of editing
`CHANGELOG.md` (#765, owner decision X17): parallel PRs no longer conflict on
the top of the changelog.

- **Name:** `<slug>.<type>.md`. The slug is the PR's topic or number, in
  lowercase letters, digits and dashes (`dose-slot`, `771`). The type is one
  of `added`, `changed`, `deprecated`, `removed`, `fixed`, `security`: the
  `CHANGELOG.md` section it goes under.

- **Body:** one or more bullets in `CHANGELOG.md`'s style, a continuation line
  indented by two spaces, no headings:

  ```markdown
  - **Weight estimate model** — learned from the shots a scale weighed
    (#675). Android and web.
  ```

- **Two kinds of change in one PR:** one fragment each, e.g.
  `dose-slot.added.md` and `dose-slot.fixed.md`.

- **No user-facing change** (CI, tests, refactors): no fragment.

`node scripts/changelog.mjs check` validates them (CI's web job and the
pre-push hook run it). At release, `scripts/cut-release.sh` folds them into
`CHANGELOG.md`'s `## [Unreleased]` section and deletes them; `just changelog`
does the same by hand.
