# Action files

One file per screen: what each of the four layouts offers there. A control on
one layout only is either listed as a gap with a reason, or a failing test.

- `webWide`, `webPhone`: `web/src/lib/actions/screen-actions.vitest.ts`
- `androidWide` (tablet), `androidPhone`: `ScreenActionsTest.kt`

Each test draws the real screen with one of everything on it, opens its menus
and compares every control it finds with the file. `shown` holds a layout's
labels as drawn: the accessible name or `<label>` on the web; the first text, else the
icon's name, on Android; `×2` when two controls share one. `gaps` says why a
layout hasn't got the action, or where it is instead. Every layout is in one of
the two. Start the reason with “Missing” when nobody has decided on the gap.

Not read: steppers, presets and typed values, controls with no label, a row an
Android phone's sheet greys out (the test leaves none greyed), the way out of a
sheet and the buttons that open a menu.

When a test fails: list the control under its action (or a new one), say what
the other three layouts do, then regenerate `docs/capabilities.md`:

```sh
cd core && UPDATE_CAPABILITIES=1 cargo test -p de1-domain --test capabilities
```
