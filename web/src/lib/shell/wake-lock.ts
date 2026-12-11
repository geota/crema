/**
 * Screen Wake Lock — "Keep screen on" (#615).
 *
 * Whether to hold the screen is the core's answer ({@link holdsScreen}, the
 * same rule Android maps to `FLAG_KEEP_SCREEN_ON`); this module only holds
 * the platform lock. One module-level sentinel; {@link setScreenWakeLock} is
 * idempotent and safe to call from a reactive effect on every snapshot
 * change. The layout recomputes its visible-only policy on visibility changes.
 *
 * Feature-detected: on browsers without the API (or in insecure contexts,
 * where `navigator.wakeLock` is absent) everything is a silent no-op — the
 * Settings row surfaces support via {@link wakeLockSupported}.
 */
import type { ScreenHoldInput } from '#lib/core/crema-core.js';
import { holdsScreenJson } from '#lib/wasm/de1_wasm.js';

/** Whether this browser exposes the Screen Wake Lock API. */
export const wakeLockSupported =
	typeof navigator !== 'undefined' && 'wakeLock' in navigator;

let sentinel: WakeLockSentinel | null = null;
/** The desired state — drives visibility re-acquire. */
let wantActive = false;
let acquiring = false;
/** A new request to hold arrived while an older one was still pending. */
let reacquirePending = false;

function visible(): boolean {
	return typeof document !== 'undefined' && document.visibilityState === 'visible';
}

function releaseHeld(): void {
	const held = sentinel;
	sentinel = null;
	if (held !== null) void held.release().catch(() => {});
}

/**
 * The core's answer (`de1_domain::holds_screen`): the setting holds the
 * screen while a shot, steam, hot water or a flush runs; a live guided step,
 * a firmware flash and the idle display policy hold it independently. A failed core
 * call (the wasm not loaded yet) holds nothing.
 */
export function holdsScreen(input: ScreenHoldInput): boolean {
	try {
		return JSON.parse(holdsScreenJson(JSON.stringify(input))) === true;
	} catch {
		return false;
	}
}

async function acquire(): Promise<void> {
	if (!wakeLockSupported || acquiring || sentinel !== null || !wantActive || !visible()) return;
	acquiring = true;
	reacquirePending = false;
	try {
		const granted = await navigator.wakeLock.request('screen');
		// The idle deadline can expire, or the tab can hide, while permission
		// is pending. Never keep a late grant unless the policy still wants it.
		if (!wantActive || !visible()) {
			void granted.release().catch(() => {});
			return;
		}
		if (granted.released) return;
		sentinel = granted;
		granted.addEventListener('release', () => {
			if (sentinel === granted) sentinel = null;
		});
	} catch {
		// Battery saver / permission policy: degrade to the OS timeout.
	} finally {
		acquiring = false;
		// A hide/show or policy off/on may have coalesced into this older
		// request. Its rejection or released grant must not swallow the new
		// foreground hold. Consume that transition once; an ordinary refusal
		// must never cause a self-sustaining permission retry loop.
		const retry = reacquirePending;
		reacquirePending = false;
		if (retry && sentinel === null && wantActive && visible()) void acquire();
	}
}

/** Hold the visible screen or let the OS sleep it. */
export function setScreenWakeLock(active: boolean): void {
	const next = active && visible();
	if (next && !wantActive && acquiring) reacquirePending = true;
	wantActive = next;
	if (wantActive) void acquire();
	else releaseHeld();
}

/** Ask before leaving the page while a firmware flash runs. */
function onBeforeUnload(e: BeforeUnloadEvent): void {
	e.preventDefault();
	// Legacy browsers need a returnValue to show the prompt.
	e.returnValue = '';
}

let unloadGuard = false;

/**
 * Guard against leaving the page while a firmware flash runs (`true` from
 * the Sleep request to the verify verdict). Closing the tab mid-flash leaves
 * the DE1 on its old firmware, but wastes the upload, so the browser's
 * "Leave site?" prompt asks first. (The flash holds the screen through
 * {@link holdsScreen}.)
 */
export function setFirmwareUnloadGuard(active: boolean): void {
	if (active === unloadGuard || typeof window === 'undefined') return;
	unloadGuard = active;
	if (active) window.addEventListener('beforeunload', onBeforeUnload);
	else window.removeEventListener('beforeunload', onBeforeUnload);
}
