#!/usr/bin/env bash
# #613 / #604 guardrails for Android exports:
#
# - No file content in a share intent: `EXTRA_TEXT` (by any spelling: the
#   constant, its string `android.intent.extra.TEXT`, or ShareCompat's
#   `setText`) only in the one text-share helper (ui/TextShare.kt `shareText`, for a link, a crash
#   report, the diagnostics). File content goes as a file (`shareFile`, a
#   content Uri) or through the save picker: intent extras cross a Binder
#   transaction, which fails past about 1 MB (#625).
# - One zip writer: `ZipOutputStream` or `JarOutputStream` (any use, an import
#   alias included) only in persist/ZipWriter.kt (every whole-file export) and
#   ui/BackupStream.kt (the streaming backup).
#
# Tests are left out. Run from anywhere (CI web job, pre-push hook).
set -euo pipefail
cd "$(dirname "$0")/.."

SRC='android/app/src/main/*.kt'
TEXT_SHARE='android/app/src/main/java/coffee/crema/ui/TextShare.kt'
ZIP_WRITER='android/app/src/main/java/coffee/crema/persist/ZipWriter.kt'
BACKUP_STREAM='android/app/src/main/java/coffee/crema/ui/BackupStream.kt'

status=0

if git grep -nwE 'EXTRA_TEXT|android\.intent\.extra\.TEXT|ShareCompat' -- "$SRC" ":!$TEXT_SHARE"; then
	echo "::error::EXTRA_TEXT above outside $TEXT_SHARE: share file content with shareFile or the save picker, short text with shareText (#613)." >&2
	status=1
fi

if git grep -nwE 'ZipOutputStream|JarOutputStream' -- "$SRC" ":!$ZIP_WRITER" ":!$BACKUP_STREAM"; then
	echo "::error::A zip writer above outside $ZIP_WRITER: write through writeZip, the shell's one zip writer (#613)." >&2
	status=1
fi

if [[ $status -eq 0 ]]; then
	echo "android exports: EXTRA_TEXT only in the text-share helper; one zip writer"
fi
exit $status
