/**
 * What the saver's overlay card shows (SS3, #841): the shell's projection of
 * its own readouts onto the core's `SaverSnapshot`, Android's
 * `MainUiState.saverSnapshot` and `LastShot.saverText`. The wording is the
 * core's (`saver_status_lines`, `saver_bean_line`); this only gathers inputs
 * and picks which optional rows fit.
 */
import type { MaintenanceReadout, SaverBeanLine, SaverFreshness, SaverLine, SaverSnapshot, SaverWeatherIcon, SaverWeatherLine } from '#lib/core/crema-core.js';
import type { CompletedShot, UiSnapshot } from '#lib/state/ui-state.svelte.js';
import { formatWeight, type WeightUnit } from '#lib/settings/index.js';

/** The device's short local time, "7:42" or "07:42". */
export function saverClockText(wallMs: number, locale?: string): string {
	return new Intl.DateTimeFormat(locale, { hour: 'numeric', minute: '2-digit' }).format(new Date(wallMs));
}

/**
 * The machine readouts the saver reads. During a new link's handshake the
 * previous connection's telemetry is withheld; with no link, nothing is
 * claimed about the machine.
 */
export function saverSnapshotOf(
	ui: UiSnapshot,
	wakeWithSaver: boolean,
	maintenance: MaintenanceReadout | null,
	locale?: string
): SaverSnapshot {
	const ready = ui.de1State === 'ready';
	const connected = ready || ui.de1State === 'connecting' || ui.de1State === 'subscribing';
	// From when the seconds came: they don't move with the clock.
	const secs = ui.timeToReady?.secs;
	const readyWallMs = secs != null && ui.timeToReadyFromWallMs != null ? ui.timeToReadyFromWallMs + secs * 1000 : null;
	return {
		connected,
		state: ready ? (ui.machineStateName ?? undefined) : undefined,
		substate: ready ? (ui.machineSubstate ?? undefined) : undefined,
		machineError: ready ? (ui.machineError ?? undefined) : undefined,
		wakeWithSaver,
		readyTime: ready && readyWallMs != null ? saverClockText(readyWallMs, locale) : undefined,
		tankDepthMm: ready ? (ui.waterLevel ?? undefined) : undefined,
		refillThresholdMm: ready ? (ui.waterRefillThreshold ?? undefined) : undefined,
		maintenance: maintenance ?? undefined
	};
}

/** "Last shot 8:04 · 39.6 g · 31 s": a finished shot only; a missing weight
 *  is left out, never shown as zero. `completedAt` is `performance.now()`. */
export function lastShotText(
	shot: CompletedShot | null,
	unit: WeightUnit,
	nowWallMs: number,
	nowPerfMs: number,
	locale?: string
): string | null {
	if (!shot || !(shot.completedAt > 0)) return null;
	const wall = nowWallMs - Math.max(0, nowPerfMs - shot.completedAt);
	const parts = [`Last shot ${saverClockText(wall, locale)}`];
	if (shot.yieldOut != null && Number.isFinite(shot.yieldOut)) parts.push(formatWeight(shot.yieldOut, unit));
	parts.push(`${Math.round(shot.duration / 1000)} s`);
	return parts.join(' · ');
}

/** What the card shows at a wall-clock time. */
export interface SaverOverlayData {
	readonly machine: readonly SaverLine[];
	readonly bean: SaverBeanLine | null;
	readonly lastShot: string | null;
	readonly weather: SaverWeatherLine | null;
}

/** One row of the card. */
export interface SaverRow {
	readonly text: string;
	/** A machine line's tone, or a bean's freshness; neither for the last shot. */
	readonly tone?: SaverLine['tone'];
	readonly freshness?: SaverFreshness;
	readonly icon?: SaverWeatherIcon;
}

/** The card shows the machine lines and up to 3 rows in all. */
export const SAVER_MAX_ROWS = 3;

/**
 * The card's rows: the machine lines first, then the optional rows (weather,
 * beans, last shot) in the room left. When they don't fit, a window of them cycles
 * with `rotation` (the core's 20 s step).
 */
export function saverRows(
	machine: readonly SaverLine[],
	bean: SaverBeanLine | null,
	lastShot: string | null,
	rotation: number,
	weather: SaverWeatherLine | null = null
): SaverRow[] {
	const fixed: SaverRow[] = machine.slice(0, SAVER_MAX_ROWS).map((l) => ({ text: l.text, tone: l.tone }));
	const optional: SaverRow[] = [];
	if (weather) optional.push({ text: weather.text, icon: weather.icon ?? undefined });
	if (bean) {
		const text = [bean.text.trim() === '' ? null : bean.text, bean.shotsLeft ?? null].filter((t): t is string => t !== null).join(' · ');
		if (text !== '') optional.push({ text, freshness: bean.freshness });
	}
	if (lastShot) optional.push({ text: lastShot });
	const room = Math.max(0, SAVER_MAX_ROWS - fixed.length);
	if (optional.length <= room) return [...fixed, ...optional];
	const start = Math.max(0, Math.floor(rotation));
	const extras = Array.from({ length: room }, (_, i) => optional[(start + i) % optional.length]);
	return [...fixed, ...extras];
}
