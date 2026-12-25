#!/usr/bin/env bash
# Starts a built Crema APK on the running emulator, as a user's device would,
# and fails when it doesn't stay up. The unit tests run unshrunk code on the
# JVM; this is the only check that starts what R8 made of the app.
#
#   android-launch-check.sh APK [STABLE_APK]
#
# With STABLE_APK, that is installed and opened first and APK updates it, as a
# user's update does (both need the same signature). Then, each step failing on
# any crash of Crema's process:
#   1. APK is installed over what is there: MY_PACKAGE_REPLACED starts it in
#      the background, with no screen.
#   2. It is opened: the first screen (its tabs, not the crash recovery
#      screen) comes up, and the same process still shows it HOLD_S later.
#   3. It is stopped and opened again from cold: the same.
#   4. Its process is killed and a widget update starts it in the background.
#
# Steps 1 and 4 also fail when nothing started the process: a check that
# started nothing proves nothing. Needs an emulator that allows `adb root`
# (a google_apis image, not a Play Store one): only the system may send a
# widget update.
set -euo pipefail

PKG=dev.maceiras.crema
ACTIVITY=$PKG/coffee.crema.ui.MainActivity
WIDGET=$PKG/coffee.crema.widget.CremaWidgetReceiver
# Longer than the 8 s after which Crema counts a start as stable
# (SafeMode.bootStable): stopped sooner, the next start shows crash recovery.
HOLD_S=15
SCREEN_WAIT_S=120
OUT=${OUT:-launch-check}

apk=${1:?usage: android-launch-check.sh APK [STABLE_APK]}
stable=${2:-}
mkdir -p "$OUT"
step=setup

say() { printf '\n== %s\n' "$*"; }

fail() {
  echo "::error::$step: $*"
  echo '--- logcat -b crash'
  adb logcat -b crash -d | tail -n 200 || true
  echo '--- how its processes ended'
  adb shell dumpsys activity exit-info "$PKG" | head -n 60 || true
  adb logcat -b all -d > "$OUT/logcat.txt" 2>/dev/null || true
  adb exec-out screencap -p > "$OUT/screen.png" 2>/dev/null || true
  exit 1
}

pid() { adb shell pidof "$PKG" | tr -d '\r' || true; }

# Java and native crashes of Crema's process since the last clear.
no_crash() {
  local crashes ended
  crashes=$(adb logcat -b crash -d)
  if grep -qE "Process: $PKG|>>> $PKG <<<" <<< "$crashes"; then fail 'Crema crashed'; fi
  # 4: exception, 5: native crash, 7: failed to initialise.
  ended=$(adb shell dumpsys activity exit-info "$PKG")
  if grep -qE 'reason=(4|5|7) ' <<< "$ended"; then fail 'Crema crashed (its exit record)'; fi
}

# The process was started since the last clear, for $1 (the event's kind of
# start) and a component or action matching $2:
# am_proc_start: [0,4242,10190,dev.maceiras.crema,broadcast,{…/….WakeAlarmReceiver}]
started_for() {
  local starts
  for _ in $(seq 30); do
    starts=$(adb logcat -b events -d -s am_proc_start)
    if grep -qE "$PKG,$1,.*($2)" <<< "$starts"; then return 0; fi
    no_crash
    sleep 1
  done
  echo "$starts"
  fail "no $1 start of Crema for $2"
}

# Whether Crema's own first screen is showing: two of its tabs.
first_screen() {
  adb shell uiautomator dump /sdcard/launch-check.xml > /dev/null 2>&1 || return 1
  adb exec-out cat /sdcard/launch-check.xml > "$OUT/screen.xml" || return 1
  grep -q "package=\"$PKG\"" "$OUT/screen.xml" &&
    grep -qE '(text|content-desc)="Brew"' "$OUT/screen.xml" &&
    grep -qE '(text|content-desc)="History"' "$OUT/screen.xml"
}

open_and_hold() {
  local before after
  adb shell am start -W -n "$ACTIVITY" -a android.intent.action.MAIN -c android.intent.category.LAUNCHER | tr -d '\r'
  local deadline=$((SECONDS + SCREEN_WAIT_S))
  until first_screen; do
    no_crash
    ((SECONDS < deadline)) || { cat "$OUT/screen.xml" 2> /dev/null || true; fail "the first screen isn't up after $SCREEN_WAIT_S s"; }
    sleep 2
  done
  before=$(pid)
  [ -n "$before" ] || fail 'no process behind the first screen'
  echo "first screen up, pid $before"
  sleep "$HOLD_S"
  no_crash
  after=$(pid)
  [ "$before" = "$after" ] || fail "the process went from $before to ${after:-none} within $HOLD_S s"
  first_screen || first_screen || fail "the first screen is gone after $HOLD_S s"
  echo "still up after $HOLD_S s"
}

clear_logs() { adb logcat -b all -c || { sleep 2; adb logcat -b all -c; }; }

# In the background with no process, but not force-stopped: a stopped app gets
# no broadcasts.
to_background_dead() {
  adb shell input keyevent KEYCODE_HOME
  for _ in $(seq 30); do
    adb shell am kill "$PKG"
    sleep 1
    [ -n "$(pid)" ] || return 0
  done
  fail "its process can't be killed in the background"
}

adb root > /dev/null
adb wait-for-device
[ "$(adb shell id -u | tr -d '\r')" = 0 ] || fail 'this emulator image has no adb root'
abis=$(adb shell getprop ro.product.cpu.abilist | tr -d '\r')
echo "Android $(adb shell getprop ro.build.version.release | tr -d '\r') (API $(adb shell getprop ro.build.version.sdk | tr -d '\r')), ABIs $abis"
[[ $abis == *arm64-v8a* ]] || fail "the emulator can't run arm64 code (its ABIs: $abis)"
# A slow emulator's "System UI isn't responding" would cover the app.
adb shell settings put global hide_error_dialogs 1
# So would Android's own "Viewing full screen" hint, on the first full screen.
adb shell settings put secure immersive_mode_confirmations confirmed
adb shell input keyevent KEYCODE_WAKEUP
adb shell wm dismiss-keyguard
adb uninstall "$PKG" > /dev/null 2>&1 || true

# `-g`: a permission prompt would cover the first screen.
if [ -n "$stable" ]; then
  step='the stable build'
  say "Install and open the last stable build: $(basename "$stable")"
  adb install -g "$stable" || fail 'it does not install'
  clear_logs
  open_and_hold
else
  step='first install'
  say 'First install (no stable build to update from)'
  adb install -g "$apk" || fail 'it does not install'
  # A new app is stopped until it is opened, and a stopped app isn't told it
  # was replaced.
  clear_logs
  open_and_hold
fi
to_background_dead

step='1 update, background start'
say "$step"
clear_logs
adb install -r -g "$apk" || fail 'it does not install over the build before it'
adb shell "dumpsys package $PKG" | sed -n 's/^ *versionName=/now on /p' | tail -n 1
started_for broadcast 'WakeAlarmReceiver|MY_PACKAGE_REPLACED'
sleep "$HOLD_S"
no_crash
echo 'started in the background, no crash'

step='2 first launch'
say "$step"
to_background_dead
open_and_hold

step='3 cold restart'
say "$step"
adb shell am force-stop "$PKG"
[ -z "$(pid)" ] || fail 'still running after a stop'
open_and_hold

step='4 widget update, background start'
say "$step"
to_background_dead
clear_logs
adb shell am broadcast -a android.appwidget.action.APPWIDGET_UPDATE -n "$WIDGET" --eia appWidgetIds 1
started_for broadcast CremaWidgetReceiver
sleep "$HOLD_S"
no_crash
echo 'started in the background, no crash'

say 'Crema starts'
