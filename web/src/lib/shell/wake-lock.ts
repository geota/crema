/**
 * Screen Wake Lock — "Keep screen on" (#615).
 *
 * Whether to hold the screen is the core's answer ({@link holdsScreen}, the
 * same rule Android maps to `FLAG_KEEP_SCREEN_ON`); this module only holds
 * the platform lock. One module-level sentinel; {@link setScreenWakeLock} is
 * idempotent and safe to call from a reactive effect on every snapshot
 * change. The platform auto-releases the lock when the tab hides, so a
 * `visibilitychange` listener re-acquires it if it is still wanted when the
 * tab returns.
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

/**
 * The core's answer (`de1_domain::holds_screen`): the setting holds the
 * screen while a shot, steam, hot water or a flush runs; a live guided step,
 * a firmware flash and the saver hold it whatever the setting. A failed core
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
	if (!wakeLockSupported || sentinel !== null) return;
	try {
		sentinel = await navigator.wakeLock.request('screen');
		// The UA can release at any time (tab hidden, battery saver) — clear
		// our handle so the next acquire() isn't a stale no-op.
		sentinel.addEventListener('release', () => {
			sentinel = null;
		});
	} catch {
		// NotAllowedError (battery saver, permissions policy) — degrade to
		// no lock; the shot proceeds, the screen may dim. Not worth a toast.
		sentinel = null;
	}
}

/** Hold the screen (`true`) or let it sleep, as {@link holdsScreen} answers. */
export function setScreenWakeLock(active: boolean): void {
	wantActive = active;
	if (wantActive) {
		void acquire();
	} else if (sentinel !== null) {
		void sentinel.release();
		sentinel = null;
	}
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

// Re-acquire when the tab becomes visible while the lock is wanted (the UA
// released it on hide). The `typeof document` guard keeps adapter-static's
// build-time evaluation off the DOM.
if (typeof document !== 'undefined') {
	document.addEventListener('visibilitychange', () => {
		if (document.visibilityState === 'visible' && wantActive) void acquire();
	});
}
