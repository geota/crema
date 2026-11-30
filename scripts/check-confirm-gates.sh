#!/usr/bin/env bash
# #602 G5 / #608: a typed confirm word is written in one place per shell, the
# confirm adapter, which renders a `ConfirmLevel` (from the core where it
# decides one, such as the restore plan's `confirm`). Any other call site that
# hard-codes `requireTyped` with a string literal fails, and so does one that
# builds a typed level by hand, so the next destructive action can't pick its
# own gate.
#
#   web:     web/src/lib/components/shared/confirm-dialog.svelte.ts
#   Android: android/app/src/main/java/coffee/crema/ui/components/CremaComponents.kt
#
# Tests are left out: they assert the words. Run from anywhere (CI web job,
# pre-push hook).
set -euo pipefail
cd "$(dirname "$0")/.."

WEB_ADAPTER='web/src/lib/components/shared/confirm-dialog.svelte.ts'
ANDROID_ADAPTER='android/app/src/main/java/coffee/crema/ui/components/CremaComponents.kt'

status=0

# web: `requireTyped: 'ERASE'`, `requireTyped = "x"`, a template literal, one
# behind a condition (`requireTyped: wipe ? 'ERASE' : undefined`), or a
# hand-built `{ type: 'typed', … }` level.
if git grep -nE "requireTyped[[:space:]]*[:=][^,;]*['\"\`]|type:[[:space:]]*['\"]typed['\"]" -- \
	'web/src/*.ts' 'web/src/*.svelte' 'web/src/*.js' \
	":!$WEB_ADAPTER" ':!web/src/lib/core/crema-core.ts' \
	':!*.vitest.ts' ':!*.test.ts' ':!*.spec.ts'; then
	echo "::error::A typed confirm word above is hard-coded outside $WEB_ADAPTER: take the level from the core plan, or add a named level there (#602)." >&2
	status=1
fi

# Android: `requireTyped = "ERASE"` (and a raw string), one behind a condition
# (`requireTyped = if (wipe) "ERASE" else null`), or a hand-built
# `ConfirmLevel.Typed("…")`.
if git grep -nE 'requireTyped[[:space:]]*=[^,]*"|ConfirmLevel\.Typed\([[:space:]]*"' -- \
	'android/app/src/main/*.kt' ":!$ANDROID_ADAPTER"; then
	echo "::error::A typed confirm word above is hard-coded outside $ANDROID_ADAPTER: pass a ConfirmLevel as \`level\` (#602)." >&2
	status=1
fi

[ "$status" -eq 0 ] && echo "confirm gates: typed words only in the adapters"
exit "$status"
