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
	timeToReadyTick,
	ttrBar,
	ttrWarmed,
	ttrTemps
} from './time-to-ready.js';

function view(status: TtrStatus, extra: Partial<TimeToReadyView> = {}): TimeToReadyView {
	return { status, priorRows: 0, headC: 72.4, targetC: 88, ...extra };
}

describe('time to ready', () => {
	it('counts a view on through the core', () => {
		const v = view(TtrStatus.Estimating, { secs: 48, countdownRate: 0.5 });
		expect(timeToReadyTick(v, 3_000)).toMatchObject({ view: { secs: 47 }, copy: { value: '0:47' }, nextMs: 1_000 });
		// A clock set back, or a fraction of a millisecond, is no error.
		expect(timeToReadyTick(v, -5_000)?.copy.value).toBe('0:48');
		expect(timeToReadyTick(v, 0.4)?.copy.value).toBe('0:48');
		expect(timeToReadyTick(null, 0)).toBeNull();
	});

	it('words an estimate through the core', () => {
		const copy = timeToReadyCopy(
			view(TtrStatus.Estimating, { secs: 170, source: TtrSource.Blend, priorRows: 6, progress: 0.4 })
		);
		expect(copy?.phone).toBe('Heating · ready in 2:50');
		expect(copy?.foot).toBe('Heating · ~3 min');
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

	it('says the group is still warming, in the person\'s unit, without another Ready (#1486)', () => {
		const warming = (headC: number): TimeToReadyView =>
			view(TtrStatus.Ready, { warmedUpInS: 33, stillWarming: true, headC });
		const line = (unit: 'C' | 'F'): string => ttrWarmed(warming(77.7), timeToReadyCopy(warming(77.7))!, unit);
		expect(line('C')).toBe('Group still warming · 78° → 88°');
		expect(line('F')).toBe('Group still warming · 172° → 190°');
		// Each degree is an event: only the first is the moment it became ready.
		const events = [view(TtrStatus.AlmostReady), warming(77.7), warming(78.8), warming(79.9), view(TtrStatus.Inactive)];
		expect(events.filter((v, i) => becameReady(events[i - 1], v))).toEqual([events[1]]);
		expect(ttrBar(warming(77.7))).toBeNull();
	});

	it('puts "Ready ·" on the title once and takes it off', () => {
		expect(readyTitle('Crema', true)).toBe('Ready · Crema');
		expect(readyTitle('Ready · Crema', true)).toBe('Ready · Crema');
		expect(readyTitle('Ready · Crema', false)).toBe('Crema');
		expect(readyTitle('Crema', false)).toBe('Crema');
	});
});
