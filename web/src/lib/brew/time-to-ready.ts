/**
 * `#lib/brew/time-to-ready` — time to ready on web (#671): while the DE1
 * heats after a wake, when it will be ready.
 *
 * The core decides everything — the session, the estimate, the countdown,
 * the learning (`de1-app/src/warmup.rs`) — and words it
 * (`de1_domain::time_to_ready_copy`, conformance-pinned with Android). It
 * sends a view every 10 s or so; a card on screen counts the seconds in
 * between with the core's own rule (`ttr-ticker.svelte.ts`, #1485). This
 * module only calls the wasm bridge, and holds the two web-only alerts: an
 * in-page chime on Ready and a "Ready ·" title prefix while the tab is hidden.
 */
import { TtrStatus, type TimeToReadyView, type TtrCopy, type TtrTick } from '#lib/core/crema-core.js';
import { timeToReadyCopyJson, timeToReadyTickJson } from '#lib/wasm/de1_wasm.js';
import { convertTemp } from '#lib/settings/format.js';
import type { TempUnit } from '#lib/settings/store.svelte.js';

/** The prefix the document title takes while the tab is hidden and the DE1 is ready. */
export const READY_TITLE_PREFIX = 'Ready · ';

/** The core's words for `view`; `null` with no view, Inactive, or before the wasm loads. */
export function timeToReadyCopy(view: TimeToReadyView | null | undefined): TtrCopy | null {
	if (view == null || view.status === TtrStatus.Inactive) return null;
	try {
		return JSON.parse(timeToReadyCopyJson(JSON.stringify(view))) as TtrCopy;
	} catch {
		return null;
	}
}

/** The core's `view` and its words `elapsedMs` after it came; `null` as {@link timeToReadyCopy}. */
export function timeToReadyTick(view: TimeToReadyView | null | undefined, elapsedMs: number): TtrTick | null {
	if (view == null || view.status === TtrStatus.Inactive) return null;
	try {
		const elapsed = Math.min(Math.max(0, Math.round(elapsedMs)), 0x7fff_ffff);
		return JSON.parse(timeToReadyTickJson(JSON.stringify(view), elapsed)) as TtrTick;
	} catch {
		return null;
	}
}

/** The machine is heating after a wake (any status but Inactive and Ready). */
export function isHeating(view: TimeToReadyView | null | undefined): boolean {
	return view != null && view.status !== TtrStatus.Inactive && view.status !== TtrStatus.Ready;
}

/** `72° → 88°`: the head and its target, for "Heating" with no estimate. */
export function ttrTemps(view: TimeToReadyView, unit: TempUnit): string | null {
	if (view.headC == null) return null;
	const deg = (c: number): string => `${Math.round(Number(convertTemp(c, unit).value))}°`;
	return view.targetC == null ? deg(view.headC) : `${deg(view.headC)} → ${deg(view.targetC)}`;
}

/** The line under Ready: "Warmed up in 0:33", or "Group still warming · 78° → 88°". Empty with none. */
export function ttrWarmed(view: TimeToReadyView, copy: TtrCopy, unit: TempUnit): string {
	const temps = copy.warmedTemps ? ttrTemps(view, unit) : null;
	return temps ? `${copy.warmed} · ${temps}` : copy.warmed;
}

/** The warm-up bar's fill, 0–1, or `null` when the bar doesn't show. */
export function ttrBar(view: TimeToReadyView | null | undefined): number | null {
	const copy = timeToReadyCopy(view);
	if (view == null || copy == null || view.progress == null || !isHeating(view)) return null;
	if (!copy.hasEta && view.status !== TtrStatus.AlmostReady) return null;
	return Math.min(1, Math.max(0, view.progress));
}

/** The firmware just left Heating for Ready: chime, and mark a hidden tab's title. */
export function becameReady(
	prev: TimeToReadyView | null | undefined,
	next: TimeToReadyView | null | undefined
): boolean {
	return isHeating(prev) && next?.status === TtrStatus.Ready;
}

/** `title` with the "Ready ·" prefix on (`ready`) or off, never doubled. */
export function readyTitle(title: string, ready: boolean): string {
	const bare = title.startsWith(READY_TITLE_PREFIX) ? title.slice(READY_TITLE_PREFIX.length) : title;
	return ready ? `${READY_TITLE_PREFIX}${bare}` : bare;
}

let chimeCtx: AudioContext | null = null;

/**
 * A soft rising chime in the page. Best-effort: a browser that hasn't seen a
 * gesture on the page (autoplay policy) or has no audio stays silent.
 */
export function playReadyChime(): void {
	if (typeof window === 'undefined' || typeof AudioContext === 'undefined') return;
	try {
		chimeCtx ??= new AudioContext();
		if (chimeCtx.state === 'suspended') void chimeCtx.resume();
		const ctx = chimeCtx;
		[659, 880].forEach((freq, i) => {
			const t0 = ctx.currentTime + i * 0.18;
			const osc = ctx.createOscillator();
			const gain = ctx.createGain();
			osc.type = 'sine';
			osc.frequency.value = freq;
			gain.gain.setValueAtTime(0, t0);
			gain.gain.linearRampToValueAtTime(0.12, t0 + 0.02);
			gain.gain.linearRampToValueAtTime(0, t0 + 0.3);
			osc.connect(gain).connect(ctx.destination);
			osc.start(t0);
			osc.stop(t0 + 0.32);
		});
	} catch {
		chimeCtx = null;
	}
}
