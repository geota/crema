/**
 * The core's saver rules (SS3, #841; `de1_domain::saver`, `saver_presence`),
 * as the web shell calls them. Wording, warning priority, freshness, the busy
 * guard, night hours, the corner swap and the drift are all the core's: the
 * shell only renders. A failed call (the wasm not loaded yet) is the safe
 * answer: busy, no lines, no dimming change.
 */
import type { Bean } from '#lib/bean/index.js';
import type {
	SaverBeanLine,
	SaverBusyInput,
	SaverFrame,
	SaverFrameInput,
	SaverLine,
	SaverSnapshot,
	TimeToReadyView
} from '#lib/core/crema-core.js';
import {
	saverBeanLineJson,
	saverCacheBytes as coreSaverCacheBytes,
	saverPhotoCap as coreSaverPhotoCap,
	saverBusyJson,
	saverFrameJson,
	saverStatusLinesJson
} from '#lib/wasm/de1_wasm.js';

/** Whether the idle saver waits: a shot, steam, hot water, a flush, a
 *  maintenance run, a profile upload, a flash, or a recipe run
 *  (`RunHolds.saver`). Busy when the core can't answer. */
export function saverBusy(input: SaverBusyInput): boolean {
	try {
		return JSON.parse(saverBusyJson(JSON.stringify(input))) === true;
	} catch {
		return true;
	}
}

/** The machine overlay's lines. */
export function saverStatusLines(snapshot: SaverSnapshot, ttr: TimeToReadyView | null): SaverLine[] {
	try {
		return JSON.parse(saverStatusLinesJson(JSON.stringify({ snapshot, ttr }))) as SaverLine[];
	} catch {
		return [];
	}
}

/** The bean overlay, or null without an active bag. The library's bag
 *  serialises as the core's `Bean`. */
export function saverBeanLine(bag: Bean | null, dose: number | null, nowUnixMs: number): SaverBeanLine | null {
	try {
		return JSON.parse(saverBeanLineJson(JSON.stringify({ bag, dose, nowUnixMs: Math.floor(nowUnixMs) }))) as SaverBeanLine | null;
	} catch {
		return null;
	}
}

/** Night fallback, corner swap, drift and row rotation for one frame. */
export function saverFrame(input: SaverFrameInput): SaverFrame {
	try {
		return JSON.parse(saverFrameJson(JSON.stringify({
			...input,
			idleMs: Math.max(0, Math.floor(input.idleMs)),
			visibleMs: Math.max(0, Math.floor(input.visibleMs))
		}))) as SaverFrame;
	} catch {
		return { dimClock: false, swapCorner: false, driftX: 0, driftY: 0, rotation: 0 };
	}
}

/** The newest photos the slideshow keeps from a folder or an import. */
export function saverPhotoCap(): number {
	return coreSaverPhotoCap();
}

/** The size cap, in bytes, of the downscaled-photo cache. */
export function saverCacheBytes(): number {
	return coreSaverCacheBytes();
}
