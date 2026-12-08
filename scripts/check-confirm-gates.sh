#!/usr/bin/env bash
# #602 / #680: a confirm's gate comes from the core's table (`confirm_gate`),
# through each shell's confirm adapter, which takes a `ConfirmAction`. The
# types already stop a call site from making a confirm destructive or typed by
# hand: web's `ConfirmOptions` and Android's `CremaConfirmDialog` have no
# `danger`, `requireTyped` or `level`. This grep backs them up: it fails on a
# typed word written in shell code (a `requireTyped` literal, a hand-built
# typed level, or the core's words ERASE / UPDATE quoted outside the
# generated bindings), so the next destructive action can't pick its own gate.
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
# behind a condition (`requireTyped: wipe ? 'ERASE' : undefined`), a
# hand-built `{ type: 'typed', … }` level, or the word itself.
if git grep -nE "requireTyped[[:space:]]*[:=][^,;]*['\"\`]|type:[[:space:]]*['\"]typed['\"]|['\"](ERASE|UPDATE)['\"]" -- \
	'web/src/*.ts' 'web/src/*.svelte' 'web/src/*.js' \
	":!$WEB_ADAPTER" ':!web/src/lib/core/crema-core.ts' \
	':!*.vitest.ts' ':!*.test.ts' ':!*.spec.ts'; then
	echo "::error::A typed confirm word above is hard-coded in web: pass a ConfirmAction to confirmAction (or gateFor), and add the action to the core's confirm_gate table if it's new (#602)." >&2
	status=1
fi

# Android: `requireTyped = "ERASE"` (and a raw string), one behind a condition
# (`requireTyped = if (wipe) "ERASE" else null`), a hand-built
# `ConfirmLevel.Typed("…")`, or the word itself.
if git grep -nE 'requireTyped[[:space:]]*=[^,]*"|ConfirmLevel\.Typed\([[:space:]]*"|"(ERASE|UPDATE)"' -- \
	'android/app/src/main/*.kt' ":!$ANDROID_ADAPTER" ':!android/app/src/main/java/coffee/crema/core/*'; then
	echo "::error::A typed confirm word above is hard-coded in Android: pass a ConfirmAction as \`action\` (or use confirmGate), and add the action to the core's confirm_gate table if it's new (#602)." >&2
	status=1
fi

[ "$status" -eq 0 ] && echo "confirm gates: every typed word comes from the core"
exit "$status"
