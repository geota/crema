/**
 * The flow-calibration store (#674): it refreshes the core's view on the
 * events that move it, saves the ledger on each change, runs actions through
 * the app, and puts Undo on the toasts.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import {
	FlowCalMachine,
	FlowCalMode,
	FlowCalSource,
	FlowCalTone,
	type CoreOutput,
	type Event,
	type FlowCalProfileCopy,
	type FlowCalView,
	type RetentionView
} from '#lib/core/crema-core.js';

const { confirmDialog, saved } = vi.hoisted(() => ({
	confirmDialog: vi.fn(async () => true),
	saved: [] as string[]
}));
vi.mock('#lib/components/shared/confirm-dialog.svelte.js', () => ({ confirmDialog }));
vi.mock('#lib/state/flow-calibration-store.js', () => ({
	saveFlowCalibration: vi.fn(async (core: { flowCalibrationJson(): Promise<string> }, opts?: { replaying?: boolean }) => {
		if (!opts?.replaying) saved.push(await core.flowCalibrationJson());
	})
}));

import { getToasts, dismissToast } from '#lib/components/shared/toast.svelte.js';
import { FlowCalStore, type FlowCalCore } from './store.svelte';

const EMPTY: CoreOutput = { events: [], commands: [] };

/** The core's words for a profile, as the view carries them. */
function profileCopy(over: Partial<FlowCalProfileCopy> = {}): FlowCalProfileCopy {
	return {
		row: 'Auto · settled',
		tone: FlowCalTone.Green,
		dot: '●',
		history: [],
		relearnTitle: 'Relearn {name:a}?',
		relearnBody: 'Its learned ×1.00 is set aside and it starts again from ×1.00. You can undo this.',
		fixedToast: '{name:a} fixed at ×1.40',
		relearnToast: '{name:a} will relearn from ×1.00',
		...over
	};
}

function baseView(over: Partial<FlowCalView> = {}, copy: Partial<FlowCalProfileCopy> = {}): FlowCalView {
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
		readBack: 1000,
		inShot: false,
		activeProfileId: 'a',
		profiles: [
			{
				profileId: 'a',
				mode: FlowCalMode.Auto,
				value: 1000,
				status: { type: 'settled' },
				pendingShots: 0,
				unusuallyHigh: false,
				aboveCap: false,
				history: [],
				copy: profileCopy(copy)
			}
		],
		copy: {
			machineLine: 'Learning from your scale. Profiles with a fixed value keep it.',
			leftChoice: 'Auto',
			turnOnBody: 'Crema will adjust…\n\nReady now (from shots you\'ve already pulled):\n{name:a}  ×1.00 → ×1.12',
			switchOffToast: 'Auto flow calibration off. Profiles without a fixed value use ×1.00.',
			busyNote: 'Undo will apply when the machine is idle.',
			inShotNote: "Can't change during a shot.",
			footnote: 'Belongs to this DE1. Not part of the profile.'
		},
		...over
	};
}

/** The core's weight-estimate row (#675). */
function retentionView(over: Partial<RetentionView> = {}): RetentionView {
	return {
		machine: FlowCalMachine.Ready,
		useDefaults: false,
		fit: { baseG: 9.1, shots: 12, maeFit: 0.4, maeDefault: 1.1, adopted: true },
		baseInUseG: 9.1,
		row: 'Learned from 12 weighed shots: the puck and group hold 0.95 g per g of dose + 9.1 g.',
		button: 'Use defaults',
		buttonEnabled: true,
		useDefaultsToast: 'The weight estimate uses standard values again.',
		...over
	};
}

function fakeCore(
	views: FlowCalView[],
	retentions: RetentionView[] = [retentionView()]
): FlowCalCore & { calls: string[] } {
	let i = 0;
	let r = 0;
	const calls: string[] = [];
	const out = async (name: string): Promise<CoreOutput> => {
		calls.push(name);
		return EMPTY;
	};
	return {
		calls,
		flowCalView: async () => views[Math.min(i++, views.length - 1)]!,
		flowCalibrationJson: async () => 'ledger',
		loadFlowCalibrationJson: async () => ({ type: 'Absent' }) as never,
		flowCalSetSwitch: (on) => out(`switch:${on}`),
		flowCalSetFixed: (id, m) => out(`fixed:${id}:${m}`),
		flowCalSetMachineDefault: (m) => out(`default:${m}`),
		flowCalRelearn: (id) => out(`relearn:${id}`),
		flowCalUndo: (id) => out(`undo:${id}`),
		flowCalResolveAttention: (keep) => out(`resolve:${keep}`),
		flowCalDismissSuggestion: (id) => out(`dismiss:${id}`),
		flowCalTryAgain: () => out('tryAgain'),
		flowCalShotLine: async (id: string) => (id === 's1' ? ' auto · 5th of 5. Set {name:a} to ×1.12' : ''),
		retentionView: async () => retentions[Math.min(r++, retentions.length - 1)]!,
		retentionUseDefaults: () => out('useDefaults'),
		retentionLearnAgain: () => out('learnAgain'),
		retentionShotSuffix: async (n) => (n == null ? '' : ` · learned from ${n} weighed shots`)
	};
}

function bind(core: FlowCalCore, over: { replaying?: boolean } = {}): FlowCalStore {
	const store = new FlowCalStore();
	store.bind({
		core,
		apply: () => undefined,
		nameOf: (id) => (id === 'a' ? 'D-Flow / Q' : id),
		replaying: () => over.replaying ?? false,
		scaleConnected: () => true
	});
	return store;
}

const tick = () => new Promise((r) => setTimeout(r, 0));

beforeEach(() => {
	for (const t of getToasts()) dismissToast(t.id);
	saved.length = 0;
	confirmDialog.mockClear();
});

describe('FlowCalStore', () => {
	it('refreshes on a change and saves the ledger, never during a replay', async () => {
		const core = fakeCore([baseView(), baseView({ readBack: 1120 })]);
		const store = bind(core);
		await tick();
		expect(store.view?.readBack).toBe(1000);
		store.onEvent({ type: 'FlowCalibrationChanged' } as Event);
		await tick();
		expect(store.view?.readBack).toBe(1120);
		expect(saved).toEqual(['ledger']);
		const replaying = bind(fakeCore([baseView()]), { replaying: true });
		replaying.onEvent({ type: 'FlowCalibrationChanged' } as Event);
		await tick();
		expect(saved).toEqual(['ledger']);
	});

	it('ignores other registers and events', async () => {
		const core = fakeCore([baseView(), baseView({ readBack: 1500 })]);
		const store = bind(core);
		await tick();
		store.onEvent({ type: 'MmrValue', content: { register: 'FlushTemp', value: 1 } } as Event);
		store.onEvent({ type: 'Telemetry' } as unknown as Event);
		await tick();
		expect(store.view?.readBack).toBe(1000);
	});

	it('puts Undo on a Fixed value', async () => {
		const core = fakeCore([baseView()]);
		const store = bind(core);
		await tick();
		await store.setFixed('a', 1.4);
		const t = getToasts().at(-1);
		expect(t?.message).toBe('D-Flow / Q fixed at ×1.40');
		t?.action?.run();
		await tick();
		expect(core.calls).toEqual(['fixed:a:1.4', 'undo:a']);
	});

	it('says an undo waits for an idle machine', async () => {
		const core = fakeCore([baseView({ applying: 1400 })]);
		const store = bind(core);
		await tick();
		await store.setFixed('a', 1.4);
		expect(getToasts().at(-1)?.message).toContain('Undo will apply when the machine is idle.');
	});

	it('asks before turning on, and toasts turning off', async () => {
		const core = fakeCore([baseView({ switchOn: false })]);
		const store = bind(core);
		await tick();
		confirmDialog.mockResolvedValueOnce(false);
		await store.setSwitch(true);
		expect(core.calls).toEqual([]);
		await store.setSwitch(true);
		expect(confirmDialog).toHaveBeenCalledTimes(2);
		expect((confirmDialog.mock.calls.at(-1) as unknown as [{ message: string }])[0].message).toContain(
			'D-Flow / Q  ×1.00 → ×1.12'
		);
		expect(core.calls).toEqual(['switch:true']);
		await store.setSwitch(false);
		expect(getToasts().at(-1)?.message).toBe(
			'Auto flow calibration off. Profiles without a fixed value use ×1.00.'
		);
	});

	it('announces an Auto change once, with Undo', async () => {
		const learned = baseView({}, { autoToast: '{name:a} flow calibration ×1.00 → ×1.12' });
		learned.profiles[0]!.history = [
			{ atMs: 1, slot: 'auto' as never, old: 1000, new: 1120, source: FlowCalSource.Auto, shots: 5 }
		];
		const core = fakeCore([baseView(), learned, learned]);
		const store = bind(core);
		await tick();
		store.onEvent({ type: 'FlowCalibrationChanged' } as Event);
		await tick();
		store.onEvent({ type: 'FlowCalibrationChanged' } as Event);
		await tick();
		const autos = getToasts().filter((t) => t.message === 'D-Flow / Q flow calibration ×1.00 → ×1.12');
		expect(autos).toHaveLength(1);
		expect(autos[0]?.action?.label).toBe('Undo');
	});

	it('does nothing on a remote', async () => {
		const core = fakeCore([baseView({ remote: true })]);
		const store = bind(core);
		await tick();
		await store.setFixed('a', 1.4);
		await store.tryAgain();
		expect(core.calls).toEqual([]);
	});

	it("reads a shot's line with its names filled", async () => {
		const store = bind(fakeCore([baseView()]));
		expect(await store.shotLine('s1', 'a')).toBe(' auto · 5th of 5. Set D-Flow / Q to ×1.12');
		expect(await store.shotLine('nope', null)).toBe('');
	});

	it('runs Try again and the attention choices', async () => {
		const core = fakeCore([baseView()]);
		const store = bind(core);
		await tick();
		await store.tryAgain();
		await store.resolveAttention(true);
		await store.dismissSuggestion('a');
		expect(core.calls).toEqual(['tryAgain', 'resolve:true', 'dismiss:a']);
	});

	it('reads the weight estimate row with the view (#675)', async () => {
		const store = bind(fakeCore([baseView()]));
		await tick();
		expect(store.retention?.row).toContain('Learned from 12 weighed shots');
		expect(store.retention?.button).toBe('Use defaults');
	});

	it('puts Undo on Use defaults, which learns again (#675)', async () => {
		const core = fakeCore(
			[baseView()],
			[retentionView(), retentionView({ useDefaults: true, button: 'Learn again' })]
		);
		const store = bind(core);
		await tick();
		await store.useRetentionDefaults();
		const t = getToasts().at(-1);
		expect(t?.message).toBe('The weight estimate uses standard values again.');
		expect(store.retention?.button).toBe('Learn again');
		t?.action?.run();
		await tick();
		expect(core.calls).toEqual(['useDefaults', 'learnAgain']);
	});

	it('Learn again has no toast (#675)', async () => {
		const core = fakeCore([baseView()], [retentionView({ useDefaults: true, button: 'Learn again' })]);
		const store = bind(core);
		await tick();
		const before = getToasts().length;
		await store.learnRetentionAgain();
		expect(core.calls).toEqual(['learnAgain']);
		expect(getToasts().length).toBe(before);
	});

	it('does nothing when the row is locked: a remote, no ledger (#675)', async () => {
		const core = fakeCore(
			[baseView({ remote: true })],
			[retentionView({ machine: FlowCalMachine.Remote, buttonEnabled: false, row: 'Change on the hub.' })]
		);
		const store = bind(core);
		await tick();
		await store.useRetentionDefaults();
		await store.learnRetentionAgain();
		expect(core.calls).toEqual([]);
	});

	it('adds the model to a stored estimate only when a learned one made it (#675)', async () => {
		const store = bind(fakeCore([baseView()]));
		expect(await store.estimateSuffix(12)).toBe(' · learned from 12 weighed shots');
		expect(await store.estimateSuffix(undefined)).toBe('');
		expect(await store.estimateSuffix(null)).toBe('');
	});
});
