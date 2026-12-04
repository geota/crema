/**
 * Time to ready on web (#671): the words are the core's (the conformance
 * vector pins them for both shells); this checks the web-only parts — the
 * bar, the Ready transition that chimes, and the hidden tab's title prefix.
 */
import { describe, expect, it } from 'vitest';
import { TtrSource, TtrStatus, type TimeToReadyView } from '#lib/core/crema-core.js';
import {
	becameReady,
	isHeating,
	readyTitle,
	timeToReadyCopy,
	ttrBar,
	ttrTemps
} from './time-to-ready.js';

function view(status: TtrStatus, extra: Partial<TimeToReadyView> = {}): TimeToReadyView {
	return { status, priorRows: 0, headC: 72.4, targetC: 88, ...extra };
}

describe('time to ready', () => {
	it('words an estimate through the core', () => {
		const copy = timeToReadyCopy(
			view(TtrStatus.Estimating, { secs: 170, source: TtrSource.Blend, priorRows: 6, progress: 0.4 })
		);
		expect(copy?.phone).toBe('Heating · ready in ~3 min');
		expect(copy?.eyebrow).toBe('Heating · ready in');
		expect(copy?.source).toBe('from your last 6 cold starts');
	});

	it('shows nothing while inactive', () => {
		expect(timeToReadyCopy(null)).toBeNull();
		expect(timeToReadyCopy(view(TtrStatus.Inactive))).toBeNull();
		expect(isHeating(view(TtrStatus.Inactive))).toBe(false);
		expect(isHeating(view(TtrStatus.Ready))).toBe(false);
		expect(isHeating(view(TtrStatus.NoEstimate))).toBe(true);
	});

	it('draws the bar only with an estimate', () => {
		expect(ttrBar(view(TtrStatus.Estimating, { secs: 100, progress: 0.25 }))).toBe(0.25);
		expect(ttrBar(view(TtrStatus.AlmostReady, { secs: 5, progress: 1.3 }))).toBe(1);
		expect(ttrBar(view(TtrStatus.NoEstimate, { progress: 0.25 }))).toBeNull();
		expect(ttrBar(view(TtrStatus.Estimating, { secs: 100 }))).toBeNull();
	});

	it('names the temperatures for "Heating" with no estimate', () => {
		expect(ttrTemps(view(TtrStatus.NoEstimate), 'C')).toBe('72° → 88°');
		expect(ttrTemps(view(TtrStatus.NoEstimate, { targetC: undefined }), 'C')).toBe('72°');
		expect(ttrTemps(view(TtrStatus.NoEstimate, { headC: undefined }), 'C')).toBeNull();
	});

	it('chimes once, on the firmware leaving Heating for Ready', () => {
		const ready = view(TtrStatus.Ready, { warmedUpInS: 33 });
		expect(becameReady(view(TtrStatus.Estimating, { secs: 20 }), ready)).toBe(true);
		expect(becameReady(view(TtrStatus.NoEstimate), ready)).toBe(true);
		expect(becameReady(ready, ready)).toBe(false);
		expect(becameReady(null, ready)).toBe(false);
		expect(becameReady(view(TtrStatus.Estimating), view(TtrStatus.Inactive))).toBe(false);
	});

	it('puts "Ready ·" on the title once and takes it off', () => {
		expect(readyTitle('Crema', true)).toBe('Ready · Crema');
		expect(readyTitle('Ready · Crema', true)).toBe('Ready · Crema');
		expect(readyTitle('Ready · Crema', false)).toBe('Crema');
		expect(readyTitle('Crema', false)).toBe('Crema');
	});
});
