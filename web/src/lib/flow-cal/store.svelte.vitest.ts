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
	type CoreOutput,
	type Event,
	type FlowCalView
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

function baseView(over: Partial<FlowCalView> = {}): FlowCalView {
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
				history: []
			}
		],
		...over
	};
}

function fakeCore(views: FlowCalView[]): FlowCalCore & { calls: string[] } {
	let i = 0;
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
		flowCalShotNote: async (id) => (id === 's1' ? { counted: true, position: 2 } : null)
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
		expect(t?.message).toMatch(/^D-Flow \/ Q fixed at ×/);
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
		expect(core.calls).toEqual(['switch:true']);
		await store.setSwitch(false);
		expect(getToasts().at(-1)?.message).toBe(
			'Auto flow calibration off. Profiles without a fixed value use ×1.00.'
		);
	});

	it('announces an Auto change once, with Undo', async () => {
		const learned = baseView();
		learned.profiles = [
			{
				...learned.profiles[0]!,
				value: 1120,
				history: [{ atMs: 1, slot: 'auto' as never, old: 1000, new: 1120, source: FlowCalSource.Auto, shots: 5 }]
			}
		];
		const core = fakeCore([baseView(), learned, learned]);
		const store = bind(core);
		await tick();
		store.onEvent({ type: 'FlowCalibrationChanged' } as Event);
		await tick();
		store.onEvent({ type: 'FlowCalibrationChanged' } as Event);
		await tick();
		const autos = getToasts().filter((t) => t.message.includes('flow calibration ×1.00 → ×1.12'));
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

	it('looks up a shot note, null when there is none', async () => {
		const store = bind(fakeCore([baseView()]));
		expect(await store.shotNote('s1')).toEqual({ counted: true, position: 2 });
		expect(await store.shotNote('nope')).toBeNull();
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
});
