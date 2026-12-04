import { describe, expect, it } from 'vitest';
import {
	FlowCalMachine,
	FlowCalMode,
	FlowCalRejection,
	FlowCalSource,
	type FlowCalProfileView,
	type FlowCalStatus,
	type FlowCalView
} from '#lib/core/crema-core.js';
import {
	chip,
	flagLine,
	historyLine,
	keepLabel,
	shotLineSuffix,
	machineLine,
	rejectionShort,
	statusLine,
	suggestionsLine,
	suggestsLine,
	times
} from './copy';

function profile(status: FlowCalStatus, over: Partial<FlowCalProfileView> = {}): FlowCalProfileView {
	return {
		profileId: 'a',
		mode: FlowCalMode.Auto,
		value: 1120,
		write: 1120,
		status,
		pendingShots: 0,
		unusuallyHigh: false,
		aboveCap: false,
		history: [],
		...over
	};
}

function view(p: FlowCalProfileView[], over: Partial<FlowCalView> = {}): FlowCalView {
	return {
		machine: FlowCalMachine.Ready,
		remote: false,
		switchOn: true,
		managed: true,
		machineDefault: 1000,
		machineHistory: [],
		cap: 2000,
		fixedMin: 500,
		fixedMax: 2000,
		defaultMin: 350,
		readBack: 1120,
		inShot: false,
		activeProfileId: 'a',
		profiles: p,
		...over
	};
}

describe('flow calibration copy (§9.3)', () => {
	it('writes multipliers to two places', () => {
		expect(times(1120)).toBe('×1.12');
		expect(times(2000)).toBe('×2.00');
		expect(times(null)).toBe('× —');
		expect(times(0)).toBe('× —');
	});

	it('gives each state its row text', () => {
		const cases: [FlowCalStatus, string][] = [
			[{ type: 'machineDefault' }, 'Machine default'],
			[{ type: 'learning', content: { shots: 3 } }, 'Learning · 3 of 5 shots'],
			[{ type: 'settled' }, 'Auto · settled'],
			[{ type: 'applying', content: { from: 1060, to: 1120 } }, 'Applies ×1.12 when the machine is idle'],
			[{ type: 'fixed' }, 'Fixed'],
			[
				{ type: 'cantLearn', content: { reason: FlowCalRejection.OffTarget } },
				"Can't learn yet · pressure limit"
			],
			[{ type: 'pausedNoScale' }, 'Paused · no scale'],
			[{ type: 'measuringAgain' }, 'Measuring again · profile changed'],
			[{ type: 'attention', content: { reads: 2000, expects: 1120 } }, 'Check: changed outside Crema']
		];
		for (const [status, text] of cases) expect(statusLine(status).text).toBe(text);
		expect(statusLine({ type: 'attention', content: { reads: 2000 } }).tone).toBe('amber');
		expect(statusLine({ type: 'notApplied', content: { wanted: 1400, reads: 1000 } }).tone).toBe('amber');
		const up = statusLine({ type: 'changed', content: { old: 1060, new: 1124, at_ms: new Date(2026, 10, 21, 12).getTime() } });
		expect(up.text).toBe('Auto · ↑ 6 % on 21 Nov');
		const down = statusLine({ type: 'changed', content: { old: 1250, new: 1200 } });
		expect(down.text).toBe('Auto · ↓ 4 %');
		expect(suggestsLine(1120, 1000)).toBe('Suggests ×1.12 (+12 %)');
		expect(suggestsLine(960, 1000)).toBe('Suggests ×0.96 (−4 %)');
	});

	it('uses the short reasons after "Can\'t learn yet"', () => {
		expect(rejectionShort(FlowCalRejection.MixedFrames)).toBe('mixed steps');
		expect(rejectionShort(FlowCalRejection.NoSteadyWindow)).toBe('no steady stretch');
		expect(rejectionShort(FlowCalRejection.RatioOutsideGuard)).toBe('scale disagrees');
		expect(rejectionShort(FlowCalRejection.NoScale)).toBe('no scale connected');
	});

	it('flags high and capped values', () => {
		expect(flagLine(profile({ type: 'fixed' }, { aboveCap: true }), 2000)).toBe('Machine limit ×2.00');
		expect(flagLine(profile({ type: 'fixed' }, { unusuallyHigh: true }), 3000)).toBe(
			'Unusually high, check your scale'
		);
		expect(flagLine(profile({ type: 'fixed' }), 2000)).toBeNull();
	});
});

describe('the Brew chip (§9.6.2)', () => {
	it('labels each state, full and compact, from the read-back', () => {
		const cases: [FlowCalStatus, string, string][] = [
			[{ type: 'settled' }, '×1.12 auto', '×1.12 A'],
			[{ type: 'fixed' }, '×1.12 fixed', '×1.12 F'],
			[{ type: 'learning', content: { shots: 3 } }, '×1.12 · 3/5', '×1.12 3/5'],
			[{ type: 'suggests', content: { value: 1200 } }, '×1.12 · suggestion', '×1.12 •'],
			[{ type: 'applying', content: { from: 1120, to: 1200 } }, '×1.12 → 1.20', '×1.12 → 1.20'],
			[{ type: 'attention', content: { reads: 1120 } }, '▲ ×1.12 check', '▲ ×1.12'],
			[{ type: 'notApplied', content: { wanted: 1400, reads: 1120 } }, '▲ ×1.12 check', '▲ ×1.12']
		];
		for (const [status, full, compact] of cases) {
			const c = chip(view([profile(status)]));
			expect(c?.full).toBe(full);
			expect(c?.compact).toBe(compact);
		}
		expect(chip(view([profile({ type: 'attention', content: { reads: 1 } })]))?.amber).toBe(true);
		expect(chip(view([profile({ type: 'settled' })], { readBack: undefined }))?.full).toBe('× — auto');
		expect(chip(view([profile({ type: 'settled' })]))?.label).toBe(
			'Flow calibration ×1.12 auto, Auto · settled. Open.'
		);
	});

	it('hides for the machine default and an uncalibrated machine', () => {
		expect(chip(view([profile({ type: 'machineDefault' })]))).toBeNull();
		expect(chip(view([profile({ type: 'settled' })], { machine: FlowCalMachine.Bengle }))).toBeNull();
		expect(chip(view([profile({ type: 'settled' })], { activeProfileId: undefined }))).toBeNull();
		expect(chip(null)).toBeNull();
	});

	it("shows the shot's multiplier during a shot", () => {
		const c = chip(view([profile({ type: 'settled' })], { inShot: true, shotMultiplier: 1060 }));
		expect(c?.full).toBe('×1.06');
		expect(chip(view([profile({ type: 'settled' })], { inShot: true }))?.full).toBe('× —');
	});
});

describe('machine lines (§9.2)', () => {
	it('says why a machine is not calibrated', () => {
		expect(machineLine(view([], { machine: FlowCalMachine.Bengle }), true)).toBe(
			'Not available for this machine yet.'
		);
		expect(machineLine(view([], { machine: FlowCalMachine.NoSerial }), true)).toBe(
			"Crema can't identify this machine, so it won't calibrate it."
		);
	});

	it('follows the switch and the scale', () => {
		expect(machineLine(view([], { switchOn: false }), false)).toMatch(/^Adjust each profile's flow/);
		expect(machineLine(view([]), true)).toBe('Learning from your scale. Profiles with a fixed value keep it.');
		expect(machineLine(view([]), false)).toBe('Connect a scale to keep learning. Learned values stay in use.');
	});

	it('counts the suggestions while off', () => {
		const ps = [
			profile({ type: 'suggests', content: { value: 1120 } }, { suggestion: 1120 }),
			profile({ type: 'suggests', content: { value: 900 } }, { profileId: 'b', suggestion: 900 })
		];
		expect(suggestionsLine(view(ps, { switchOn: false }))).toBe('Your scale suggests changes for 2 profiles.');
		expect(suggestionsLine(view(ps))).toBeNull();
	});
});

describe('history and attention', () => {
	it('writes a history line', () => {
		expect(
			historyLine({ slot: 'auto' as never, old: 1060, new: 1120, source: FlowCalSource.Auto, shots: 5 })
		).toBe('Auto ×1.06 → ×1.12 (5 shots)');
		expect(historyLine({ slot: 'fixed' as never, old: undefined, new: 2000, source: FlowCalSource.Fixed, shots: 0 })).toBe(
			'Fixed none → ×2.00'
		);
	});

	it('names the machine default on Keep when that is what it sets', () => {
		expect(keepLabel(2000, FlowCalMode.Default)).toBe('Keep ×2.00 as machine default');
		expect(keepLabel(2000, FlowCalMode.Auto)).toBe('Keep ×2.00');
		expect(keepLabel(2000, FlowCalMode.Fixed)).toBe('Keep ×2.00');
	});
});

describe('the shot line (§9.6.6)', () => {
	it('says how an Auto shot counted', () => {
		expect(shotLineSuffix({ counted: true, position: 3 }, FlowCalMode.Auto, 'D-Flow / Q')).toBe(
			' auto · Counted toward calibration (3 of 5)'
		);
		expect(
			shotLineSuffix(
				{ counted: true, position: 5, check: { median: 1.12, c: 1, value: 1.12, change: true } },
				FlowCalMode.Auto,
				'D-Flow / Q'
			)
		).toBe(' auto · 5th of 5. Set D-Flow / Q to ×1.12');
		expect(
			shotLineSuffix(
				{ counted: true, position: 5, check: { median: 1.01, c: 1, value: 1.01, change: false } },
				FlowCalMode.Auto,
				'x'
			)
		).toBe(' auto · 5th of 5. No change needed.');
		expect(shotLineSuffix({ counted: false, reason: FlowCalRejection.OffTarget }, FlowCalMode.Auto, 'x')).toBe(
			' auto · Not counted: flow held back by the pressure limit'
		);
	});

	it('says fixed, or nothing, otherwise', () => {
		expect(shotLineSuffix(null, FlowCalMode.Fixed, 'x')).toBe(' fixed');
		expect(shotLineSuffix({ counted: true, position: 2 }, FlowCalMode.Default, 'x')).toBe('');
		expect(shotLineSuffix(null, null, 'x')).toBe('');
	});
});
