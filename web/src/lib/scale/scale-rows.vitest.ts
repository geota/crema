import { beforeAll, describe, expect, it } from 'vitest';
import { DoseFollowStatus, type DoseFollowView } from '#lib/core/crema-core.js';
import { initTestWasm } from '#lib/testing/test-init.js';
import {
	assignedRoles,
	brewRowStatus,
	doseRowStatus,
	hasCapabilityRows,
	rowGrams,
	rowLinkAction,
	timerClock
} from './scale-rows';

beforeAll(async () => {
	await initTestWasm();
});

const view = (status: DoseFollowStatus, extra: Partial<DoseFollowView> = {}): DoseFollowView => ({ status, ...extra });

describe('which rows the table shows', () => {
	const off = { remembered: false, status: 'disconnected' as const };
	it('none, one, or both; Dose before Brew', () => {
		expect(assignedRoles(off, off)).toEqual([]);
		expect(assignedRoles({ remembered: true, status: 'disconnected' }, off)).toEqual(['scale']);
		expect(assignedRoles(off, { remembered: false, status: 'connecting' })).toEqual(['dose-scale']);
		expect(assignedRoles({ remembered: true, status: 'connected' }, { remembered: true, status: 'reconnecting' })).toEqual([
			'dose-scale',
			'scale'
		]);
	});
});

describe('the row head', () => {
	it('battery when connected, otherwise the next step', () => {
		expect(rowLinkAction('connected')).toBeNull();
		expect(rowLinkAction('connecting')).toBe('connecting');
		expect(rowLinkAction('reconnecting')).toBe('retry');
		expect(rowLinkAction('disconnected')).toBe('reconnect');
	});
});

describe('the brew row status', () => {
	it('Live, with the timer while it runs and the scale flow', () => {
		expect(brewRowStatus('connected', false, null, null).text).toBe('Live');
		expect(brewRowStatus('connected', false, '0:12', null).text).toBe('Live · timer 0:12');
		expect(brewRowStatus('connected', false, '0:12', 1.84).text).toBe('Live · timer 0:12 · 1.8 g/s');
	});
	it('away: reconnecting in amber, disconnected for this session, failed', () => {
		expect(brewRowStatus('reconnecting', false, null, null)).toEqual({ text: 'Reconnecting…', tone: 'warn', lead: 'Reconnecting…' });
		expect(brewRowStatus('disconnected', false, null, null).text).toBe('Disconnected for this session.');
		expect(brewRowStatus('disconnected', true, null, null).text).toBe('Connection failed');
		expect(brewRowStatus('connecting', false, null, null).text).toBe('Connecting…');
	});
});

describe('the dose row status (the DoseStates board, shortened)', () => {
	const line = (v: DoseFollowView | null, fill = true) => doseRowStatus(v, 'connected', fill, 'g').text;

	it('one line per DoseFollowStatus', () => {
		expect(line(null)).toBe('Tare, then weigh');
		expect(line(view(DoseFollowStatus.Waiting))).toBe('Tare, then weigh');
		expect(line(view(DoseFollowStatus.Waiting, { aboveRange: true, liveG: 212.4 }))).toBe('212.4 g on the scale · tare with the cup on');
		expect(line(view(DoseFollowStatus.Weighing, { liveG: 14.2 }))).toBe('Weighing… holds when steady');
		expect(line(view(DoseFollowStatus.Captured, { doseG: 18.1 }))).toBe("Steady · fills Brew's dose");
		expect(line(view(DoseFollowStatus.Typed, { doseG: 18 }))).toBe('The next steady weigh replaces it');
		expect(line(view(DoseFollowStatus.Held, { doseG: 18.1 }))).toBe('Held · next shot 18.1 g');
		expect(line(view(DoseFollowStatus.Paused))).toBe('Following paused for today');
		expect(line(view(DoseFollowStatus.Used))).toBe('Used · weigh again');
		expect(line(view(DoseFollowStatus.Off), false)).toBe("Shows a weight · doesn't fill Brew's dose");
	});

	it('Steady is the green word', () => {
		expect(doseRowStatus(view(DoseFollowStatus.Captured, { doseG: 18.1 }), 'connected', true, 'g')).toMatchObject({ tone: 'ok', lead: 'Steady' });
	});

	it('Used and a dropped scale name the wall-clock time', () => {
		const at = new Date(2026, 11, 6, 7, 41).getTime();
		expect(line(view(DoseFollowStatus.Used, { usedAtMs: at }))).toBe('Used by the 7:41 shot · weigh again');
		expect(doseRowStatus(view(DoseFollowStatus.Stale, { capturedAtMs: at }), 'disconnected', true, 'g').text).toBe(
			'Disconnected · last weigh 7:41'
		);
	});

	it('reconnecting: the last weigh holds', () => {
		expect(doseRowStatus(view(DoseFollowStatus.Stale, { doseG: 18.1 }), 'reconnecting', true, 'g')).toEqual({
			text: 'Reconnecting… · last weigh holds',
			tone: 'warn',
			lead: 'Reconnecting…'
		});
		expect(doseRowStatus(null, 'reconnecting', true, 'g').text).toBe('Reconnecting…');
		expect(doseRowStatus(null, 'connecting', true, 'g').text).toBe('Connecting…');
	});

	it('follows the weight unit', () => {
		expect(doseRowStatus(view(DoseFollowStatus.Held, { doseG: 18 }), 'connected', true, 'oz').text).toMatch(/^Held · next shot 0\.6\d oz$/);
	});
});

describe('the number a row shows', () => {
	it('live while connected; a dropped dose scale keeps its last weigh, greyed', () => {
		expect(rowGrams('scale', 'connected', 36.2, null)).toEqual({ grams: 36.2, stale: false });
		expect(rowGrams('scale', 'reconnecting', 36.2, null)).toEqual({ grams: null, stale: true });
		expect(rowGrams('dose-scale', 'reconnecting', null, 18.1)).toEqual({ grams: 18.1, stale: true });
		expect(rowGrams('dose-scale', 'connecting', null, 18.1)).toEqual({ grams: null, stale: true });
	});
	it('the timer reads M:SS', () => {
		expect(timerClock(null)).toBeNull();
		expect(timerClock(72_400)).toBe('1:12');
	});
});

describe('"On the scale"', () => {
	const none = {
		flow_smoothing: false,
		anti_mistouch: false,
		auto_stop: false,
		modes: []
	};
	it('a weight-only scale has no rows', () => {
		expect(hasCapabilityRows(null)).toBe(false);
		expect(hasCapabilityRows(none)).toBe(false);
		expect(hasCapabilityRows({ ...none, flow_smoothing: true })).toBe(true);
		expect(hasCapabilityRows({ ...none, can_choose_unit: true })).toBe(true);
		// Crema can only put this one in grams.
		const gramsOnly = { ...none, can_set_unit_grams: true, can_choose_unit: false };
		expect(hasCapabilityRows(gramsOnly)).toBe(false);
		expect(hasCapabilityRows({ ...none, standby: { min: 0, max: 30 } })).toBe(true);
		for (const only of ['power_on', 'offered_modes', 'update_hint']) {
			expect(hasCapabilityRows({ ...none, [only]: null }), only).toBe(false);
			expect(hasCapabilityRows({ ...none, [only]: 'set' }), only).toBe(true);
		}
	});
});
