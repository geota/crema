/**
 * Grinder settings on a bag pick on web (grind-by-weight GW3): a scripted
 * Motto 80 drives the real `CremaApp` and the real wasm core. A pick of a bag
 * whose grind has settings sends them, Brew's grind note says so with an
 * Undo that puts the grinder back, Devices › Grinder's switch turns it off,
 * and Brew's Save stores what the grinder is set to now.
 */
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { Effect } from 'effect';
import { flushSync } from 'svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import type { CremaCore, CoreOutput } from '#lib/core/index.js';
import type { BleDevice } from './transport';
import { getBeanStore } from '#lib/bean/index.js';
import { blankBean } from '#lib/bean/model.js';
import { activateBean } from '#lib/bean/activate.js';
import { getSettingsStore } from '#lib/settings/index.js';
import { getGrinderLinkStore } from '#lib/grinder/connected-link.svelte.js';
import { getGrinderFollow } from '#lib/grinder/follow.svelte.js';
import { grinderApplyNote } from '#lib/grinder/apply.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { getBrewSelectionStore } from '#lib/brew/selection.svelte.js';
import { pickBrewRecipe } from '#lib/brew/load-verdict.js';
import { appBoot } from '#lib/state/app-boot.svelte.js';
import { dismissToast, getToasts } from '#lib/components/shared/toast.svelte.js';
import { resetBrewGrindForTest } from '#lib/brew/grind-session.svelte.js';
import { quickSavePlan, runQuickSave, type QuickSaveDeps } from '#lib/brew/quick-save.js';
import { effectiveCremaProfile, getProfileStore, newProfileId } from '#lib/profiles/index.js';

const NOTIFY = '4d543830-0003-4b80-8f00-424f4f4b4f4f';
const MOTTO = 'bookoo-motto-80';

/** One Motto message as 20-byte BLE frames. */
function frames(json: string, seq = 7): Uint8Array[] {
	const body = new TextEncoder().encode(json);
	const out: Uint8Array[] = [];
	for (let offset = 0; offset < body.length; offset += 12) {
		const chunk = body.slice(offset, offset + 12);
		const f = new Uint8Array(8 + chunk.length);
		f.set([0xa5, 0x01, seq & 0xff, seq >> 8, body.length & 0xff, body.length >> 8, offset & 0xff, offset >> 8]);
		f.set(chunk, 8);
		out.push(f);
	}
	return out;
}

const period = (grindRpm: number, feedingRpm = 50) =>
	JSON.stringify({
		broadcast: {
			periodInfo: { devState: 'IDLE', bladeGap: 480, grindRpm, feedingRpm, totalGrinds: 120, selectPreset: -1 }
		}
	});
const BASE = JSON.stringify({ broadcast: { baseInfo: { releaseVer: 103111020, snCode: 'SN0000000PLACE00', wifiName: 'PLACEHOLDER' } } });
const NO_PRESETS = JSON.stringify({ response: { grindPreset: { result: 'success', data: [] } } });
const ok = (key: string, value: number) =>
	JSON.stringify({ response: { geneSetting: { result: 'success', data: { [key]: value } } } });

/** A scripted Motto 80 as the transport sees it. */
function fakeGrinder(id = 'grinder-A') {
	const written: Uint8Array[] = [];
	/** While held, queued writes wait here, as behind a slow GATT queue. */
	let held: (() => void)[] | null = null;
	let sink: ((n: { characteristic: string; data: Uint8Array; atMs: number }) => void) | null = null;
	const device = {
		name: 'BOOKOO MT80 0011aabb',
		id,
		device: { name: 'BOOKOO MT80 0011aabb', id },
		connectionState: 'connected',
		disconnect: vi.fn(),
		setSink: (s: typeof sink) => (sink = s),
		setReconnectTimeline: () => undefined,
		setConnectRole: vi.fn(),
		onDisconnected: () => undefined,
		onStateChanged: () => undefined,
		onLinkEnded: () => undefined,
		onReconnectAttempt: () => undefined,
		onReconnected: () => undefined,
		onAdvertisement: () => undefined,
		onNotificationOverflow: () => undefined,
		connectGatt: async () => undefined,
		discoveredServiceUuids: async () => [] as string[],
		startNotifications: vi.fn(async () => undefined),
		write: vi.fn(async (_s: string, _c: string, data: Uint8Array) => void written.push(data)),
		// The guard runs when the write reaches the head of the queue.
		writeIf: vi.fn(async (_s: string, _c: string, data: Uint8Array, guard: () => boolean) => {
			if (held) await new Promise<void>((r) => held!.push(r));
			if (!guard()) return false;
			written.push(data);
			return true;
		}),
		kick: () => 'ignored-idle',
		recycle: vi.fn()
	};
	return {
		device,
		/** Hold the queue: writes wait until {@link release}. */
		hold() {
			held = [];
		},
		release() {
			const waiting = held ?? [];
			held = null;
			for (const go of waiting) go();
		},
		/** The setting writes sent so far, as "key=value". */
		settingWrites(): string[] {
			const text = written.map((f) => new TextDecoder().decode(f.slice(8))).join('');
			return [...text.matchAll(/"geneSetting":\{"op":"set","data":\{"(\w+)":(-?\d+)\}/g)].map((m) => `${m[1]}=${m[2]}`);
		},
		send(json: string, atMs: number) {
			for (const data of frames(json)) sink?.({ characteristic: NOTIFY, data, atMs });
		}
	};
}

let core: CremaCore;

beforeAll(async () => {
	await initTestWasm();
	core = await (await import('#lib/core/index.js')).loadCore();
});

beforeEach(() => {
	vi.useFakeTimers();
	localStorage.clear();
	getBeanStore().clearAll();
	getGrinderLinkStore().reload();
	getSettingsStore().reset();
	getGrinderFollow().reset();
	resetBrewGrindForTest();
	for (const t of getToasts()) dismissToast(t.id);
});

afterEach(async () => {
	await core.setGrinderFollowPaused(false);
	await core.setGrinderApplyEnabled(false);
	await core.setGrinderLink(null);
	await core.disconnectGrinder();
	vi.useRealTimers();
});

async function settle() {
	flushSync();
	await vi.advanceTimersByTimeAsync(0);
	flushSync();
	await vi.advanceTimersByTimeAsync(0);
}

/** The app with a Motto record (Brew's grinder) and a Niche, and the Motto connected and linked. */
async function connectedApp() {
	const lib = getBeanStore();
	const motto = lib.addGrinder('', MOTTO)!;
	const niche = lib.addGrinder('', 'niche-zero')!;
	lib.setActiveGrinder(motto.id);
	const { CremaApp } = await import('#lib/state/app.svelte.js');
	const runtime = {
		runPromiseExit: (effect: Effect.Effect<unknown, unknown>) => Effect.runPromiseExit(effect),
		runPromise: async () => undefined,
		runFork: () => undefined
	};
	const app = new CremaApp(core, runtime as never);
	const internals = app as unknown as {
		grinder: { attach(d: BleDevice): Promise<void> };
		applyCoreOutput(out: CoreOutput): void;
	};
	const grinder = fakeGrinder();
	await internals.grinder.attach(grinder.device as unknown as BleDevice);
	await settle();
	let now = 200;
	const send = async (json: string) => {
		grinder.send(json, now);
		now += 200;
		await settle();
	};
	/** `n` readings at the Motto's 5 Hz. */
	const readings = async (rpm: number, n = 3, feed = 50) => {
		for (let i = 0; i < n; i++) await send(period(rpm, feed));
	};
	await send(BASE);
	await readings(700);
	await send(NO_PRESETS);
	await readings(700);
	const tick = async () => {
		internals.applyCoreOutput(await core.onTick(now));
		await settle();
	};
	return { app, motto, niche, grinder, send, readings, tick };
}

/** A bag with a grind on the Motto whose settings say `settings`. */
function bag(motto: { id: string; name: string }, settings: Record<string, unknown>) {
	getBeanStore().upsertBean({
		...blankBean('bag-guji'),
		name: 'Guji',
		grinds: [{ grinderId: motto.id, grinderName: motto.name, grind: '450', starred: true, settings }]
	});
}

function note(app: Awaited<ReturnType<typeof connectedApp>>['app']) {
	const lib = getBeanStore();
	return grinderApplyNote(
		app.state.current.grinderApply,
		app.grinderApplyFor,
		{ beanId: lib.activeBeanId, grinderId: lib.activeGrinderId, recipeId: null },
		() => void app.undoGrinderApply()
	);
}

describe("a bag pick sets the grinder (GW3)", () => {
	it("sends the bag's speeds, says so on Brew, and Undo puts the grinder back", async () => {
		const t = await connectedApp();
		expect(getGrinderLinkStore().linkOf('grinder-A')).toBe(t.motto.id);
		bag(t.motto, { grindRpm: 1200 });
		await activateBean('bag-guji');
		await settle();
		await t.readings(700, 1);
		expect(t.grinder.settingWrites()).toEqual(['grindRpm=1200']);
		await t.send(ok('grindRpm', 1200));
		await t.readings(1200, 2);
		const shown = note(t.app)!;
		expect(shown.message).toContain('1200 rpm');
		expect(shown.failed).toBe(false);
		expect(shown.onUndo).not.toBeNull();

		shown.onUndo!();
		await settle();
		await t.readings(1200, 1);
		expect(t.grinder.settingWrites().at(-1)).toBe('grindRpm=700');
	});

	it("sends nothing with Devices › Grinder's switch off", async () => {
		getSettingsStore().set('grinderApplySettings', false);
		const t = await connectedApp();
		bag(t.motto, { grindRpm: 1200 });
		await activateBean('bag-guji');
		await settle();
		await t.readings(700, 3);
		expect(t.grinder.settingWrites()).toEqual([]);
	});

	it('a queued setting write is held back when the switch goes off before it reaches the head (#1099 review)', async () => {
		const t = await connectedApp();
		bag(t.motto, { grindRpm: 1200 });
		t.grinder.hold();
		await activateBean('bag-guji');
		await settle();
		await t.readings(700, 1);
		expect(t.grinder.device.writeIf).toHaveBeenCalled();
		getSettingsStore().set('grinderApplySettings', false);
		await settle();
		t.grinder.release();
		await settle();
		expect(t.grinder.settingWrites()).toEqual([]);
		// The core freed the grinder's request slot: the next pick goes.
		getSettingsStore().set('grinderApplySettings', true);
		getBeanStore().upsertBean({ ...blankBean('bag-other'), name: 'Other' });
		await activateBean('bag-other');
		await settle();
		await activateBean('bag-guji');
		await settle();
		await t.readings(700, 1);
		expect(t.grinder.settingWrites()).toEqual(['grindRpm=1200']);
	});

	it('a queued setting write is held back when Brew leaves the bag before it reaches the head (#1099 review)', async () => {
		const t = await connectedApp();
		bag(t.motto, { grindRpm: 1200 });
		getBeanStore().upsertBean({ ...blankBean('bag-other'), name: 'Other' });
		t.grinder.hold();
		await activateBean('bag-guji');
		await settle();
		await t.readings(700, 1);
		expect(t.grinder.device.writeIf).toHaveBeenCalled();
		await activateBean('bag-other');
		await settle();
		t.grinder.release();
		await settle();
		await t.readings(700, 2);
		expect(t.grinder.settingWrites()).toEqual([]);
	});

	it("Brew's Save stores what the linked grinder is set to now; another grinder's record gets none", async () => {
		const t = await connectedApp();
		await t.readings(1100, 2, 30);
		expect(t.app.grinderSettingsFor(t.motto.id)).toMatchObject({ grindRpm: 1100, feedRpm: 30 });
		expect(t.app.grinderSettingsFor(t.niche.id)).toBeNull();
		getBeanStore().upsertBean({ ...blankBean('bag-guji'), name: 'Guji' });
		getBeanStore().saveBagGrind('bag-guji', t.motto, '450', t.app.grinderSettingsFor(t.motto.id));
		expect(getBeanStore().getBean('bag-guji')!.grinds![0].settings).toMatchObject({ grindRpm: 1100, feedRpm: 30 });
	});

	it("Brew's Save writes a speed changed on the grinder alone, the grind unchanged (#1099 review)", async () => {
		const t = await connectedApp();
		await t.readings(1100, 2, 30);
		const lib = getBeanStore();
		lib.upsertBean({ ...blankBean('bag-guji'), name: 'Guji' });
		lib.saveBagGrind('bag-guji', t.motto, '450', t.app.grinderSettingsFor(t.motto.id));
		await activateBean('bag-guji');
		await settle();
		const plan = () =>
			quickSavePlan({
				bean: lib.getBean('bag-guji'),
				grinder: t.motto,
				brewGrind: '450',
				profile: null,
				overrides: {},
				lock: { shotRunning: false, guidedBrewRunning: false },
				grinderSettings: t.app.grinderSettingsFor(t.motto.id)
			});
		expect(plan().enabled).toBe(false);
		// Turned on the grinder: only the speed differs.
		await t.readings(1250, 2, 30);
		const p = plan();
		expect(p.enabled).toBe(true);
		expect(p.grind).toBe('450');
		const deps: QuickSaveDeps = {
			beans: {
				getBean: (id) => lib.getBean(id),
				saveBagGrind: (beanId, grinder, grind) =>
					lib.saveBagGrind(beanId, grinder, grind, t.app.grinderSettingsFor(grinder?.id)),
				storeBagFromCore: (bean) => lib.storeBagFromCore(bean)
			},
			profiles: getProfileStore(),
			bake: effectiveCremaProfile,
			newId: newProfileId
		};
		runQuickSave(p, deps, { profile: null, overrides: {}, copyName: null, asNew: false });
		const row = lib.getBean('bag-guji')!.grinds!.find((g) => g.grinderId === t.motto.id)!;
		expect(row.grind).toBe('450');
		expect(row.settings).toMatchObject({ grindRpm: 1250, feedRpm: 30 });
	});
});

/** A pour-over recipe with `settings` for the Motto 80 (none: no grinder settings). */
function recipe(id: string, settings?: Record<string, unknown>) {
	const store = getRecipeStore();
	const made = store.saveEdit({ ...store.builtins[0], id, name: 'Placeholder brew' });
	const doc = store.doc(made.id)!;
	store.putDoc({ ...doc, grinderSettings: settings ? [{ grinderModel: MOTTO, settings }] : [] });
	return made.id;
}

/** Brew's messages that are about the grinder. */
const messages = () =>
	getToasts()
		.filter((t) => /^(BOOKOO Motto|Grinder settings|Couldn't set)/.test(t.message))
		.map((t) => t.message);

describe('a recipe pick sets the grinder (#861)', () => {
	// Only the recipe boot brews a recipe with grinder settings.
	beforeEach(() => void (appBoot.kind = 'recipes'));
	afterEach(() => void (appBoot.kind = null));

	it('makes one submission, wins over the bag, says so on Brew, and Undo puts the grinder back', async () => {
		const t = await connectedApp();
		bag(t.motto, { grindRpm: 900 });
		getBeanStore().setActiveBean('bag-guji');
		await settle();
		const id = recipe('recipe:one', { grindRpm: 1200 });
		pickBrewRecipe(id);
		await settle();
		// At once, not at the grinder's next reading.
		expect(t.grinder.settingWrites()).toEqual(['grindRpm=1200']);
		await t.send(ok('grindRpm', 1200));
		await t.readings(1200, 2);
		expect(messages()).toEqual(['BOOKOO Motto 80 set to 1200 rpm']);
		// Picked again: nothing more is sent, and the message stays.
		pickBrewRecipe(id);
		await settle();
		await t.readings(1200, 2);
		expect(t.grinder.settingWrites()).toEqual(['grindRpm=1200']);
		const shown = getToasts().find((x) => x.message.startsWith('BOOKOO Motto'))!;
		expect(shown.action?.label).toBe('Undo');
		shown.action!.run();
		await settle();
		await t.readings(1200, 1);
		expect(t.grinder.settingWrites().at(-1)).toBe('grindRpm=700');
	});

	it('a bag that fills nothing in does not hold the write back', async () => {
		const t = await connectedApp();
		getBeanStore().upsertBean({ ...blankBean('bag-plain'), name: 'Plain' });
		getBeanStore().setActiveBean('bag-plain');
		await settle();
		pickBrewRecipe(recipe('recipe:plain', { grindRpm: 1200 }));
		await settle();
		await t.readings(700, 1);
		expect(t.grinder.settingWrites()).toEqual(['grindRpm=1200']);
	});

	it('only a pick sends: not a restored selection, nor a save that selects its recipe', async () => {
		const t = await connectedApp();
		getBrewSelectionStore().pickRecipe(recipe('recipe:restored', { grindRpm: 1200 }));
		await settle();
		await t.readings(700, 3);
		expect(t.grinder.settingWrites()).toEqual([]);
		expect(messages()).toEqual([]);
	});

	it('a queued write is held back when Brew leaves the recipe, or the switch goes off, before it reaches the head', async () => {
		for (const leave of [
			() => getBrewSelectionStore().pickRecipe(recipe('recipe:next')),
			() => getSettingsStore().set('grinderApplySettings', false)
		]) {
			const t = await connectedApp();
			t.grinder.hold();
			pickBrewRecipe(recipe('recipe:held', { grindRpm: 1200 }));
			await settle();
			await t.readings(700, 1);
			expect(t.grinder.device.writeIf).toHaveBeenCalled();
			// In the same task as the write: before the core can be told.
			leave();
			t.grinder.release();
			await settle();
			expect(t.grinder.settingWrites()).toEqual([]);
			await core.disconnectGrinder();
			getGrinderLinkStore().reload();
		}
	});

	it('waits while it grinds, says so, and leaving the recipe ends it', async () => {
		const t = await connectedApp();
		await t.send(period(700).replace('IDLE', 'GRINDING'));
		pickBrewRecipe(recipe('recipe:waits', { grindRpm: 1200 }));
		await settle();
		expect(messages()).toEqual(["BOOKOO Motto 80 is busy. It's set to 1200 rpm when it's idle."]);
		getBrewSelectionStore().pickProfile('profile:placeholder');
		await settle();
		expect(messages()).toEqual([]);
		await t.readings(700, 3);
		// Dropped in the core, not only held back at the queue.
		expect(t.grinder.device.writeIf).not.toHaveBeenCalled();
	});

	it('says why when the settings are not sent, and a recipe without any ends the message', async () => {
		getSettingsStore().set('grinderApplySettings', false);
		const t = await connectedApp();
		const id = recipe('recipe:why', { grindRpm: 1200 });
		pickBrewRecipe(id);
		await settle();
		expect(messages()).toEqual(["Grinder settings not sent: they're switched off in Devices › Grinder"]);
		getSettingsStore().set('grinderApplySettings', true);
		getBeanStore().setActiveGrinder(t.niche.id);
		await settle();
		expect(messages()).toEqual([]);
		pickBrewRecipe(id);
		await settle();
		expect(messages()).toEqual(["Grinder settings not sent: they're for BOOKOO Motto 80"]);
		pickBrewRecipe(recipe('recipe:silent'));
		await settle();
		expect(messages()).toEqual([]);
		expect(t.grinder.settingWrites()).toEqual([]);
	});
});
