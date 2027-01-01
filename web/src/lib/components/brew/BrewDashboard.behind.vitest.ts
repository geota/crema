/**
 * The earlier shot behind Brew's graph, on the real core and history.db: what
 * each choice shows before, during and after a shot, and for another profile,
 * another coffee and a pour-over.
 */
import { vi } from 'vitest';
vi.mock('#lib/shell/phone.svelte.js', () => ({ phoneLayout: { current: false } }));
const { bootHistoryDb } = vi.hoisted(() => ({ bootHistoryDb: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));
Element.prototype.animate = vi.fn(() => ({ cancel: vi.fn(), finish: vi.fn() }) as unknown as Animation);

import { afterEach, beforeEach, expect, test } from 'vitest';
import { flushSync } from 'svelte';
import { blankBean, getBeanStore } from '#lib/bean/index.js';
import { getBrewSelectionStore } from '#lib/brew/selection.svelte.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { GraphBehind } from '#lib/core/crema-core.js';
import { getHistoryStore } from '#lib/history/index.js';
import { keepHistoryLive } from '#lib/history/live.svelte.js';
import { markShot } from '#lib/history/match.js';
import type { StoredShot } from '#lib/history/model.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { blankProfile } from '#lib/profiles/model.js';
import { getSettingsStore } from '#lib/settings/index.js';
import { drive } from '#lib/state/local-recipe-kit.js';
import { realSamples, realShot } from '#lib/testing/real-shots.js';
import { steamBrew } from './recipe-steam-kit.js';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

const HOUR = 3_600_000;

test('each choice, before, during and after a shot, and for another coffee or profile', async () => {
	const { app, host, settle, machine, tab, close } = await steamBrew(bootHistoryDb);
	const stopLive = keepHistoryLive();
	const settings = getSettingsStore();
	const store = getHistoryStore();
	const own = (n: number, grams: number, hoursAgo: number, over: Partial<StoredShot> = {}): StoredShot => {
		const shot = realShot(n, realSamples(40, n));
		return { ...shot, completedAt: Date.now() - hoursAgo * HOUR, profileId: 'profile:example', bean: null, metadata: { ...shot.metadata, yieldOut: grams }, ...over } as StoredShot;
	};
	const label = () => {
		flushSync();
		return host.querySelector('.behind')?.textContent?.replace(/\s+/g, ' ').trim() ?? null;
	};
	const save = async (...rows: StoredShot[]) => {
		expect(await drive(tab.client.write({ kind: 'upsert', rows: rows.map((r) => ({ rowJson: JSON.stringify(r) })) }))).toMatchObject({ outcome: 'done' });
		await settle();
	};
	const start = () => machine(4, 5, 12_000);
	const stop = () => machine(2, 0);
	try {
		getBrewSelectionStore().clearRecipe();
		const profiles = getProfileStore();
		const brew = async (id: string) => {
			profiles.setActive(id);
			await drive(app.setDesiredProfile(profiles.get(id)!));
			await settle();
		};
		await brew('profile:example');
		const older = own(1, 41, 50);
		const last = own(2, 32, 3);
		const other = own(3, 27, 1, { profileId: 'profile:other' });
		await save(older, last, other);

		// Nothing is the default: no label, no curve.
		expect(settings.current.graphBehind).toBe(GraphBehind.Off);
		expect(label()).toBeNull();

		settings.set('graphBehind', GraphBehind.Last);
		expect(label()).toMatch(/^Behind: your shot from .*32\.0 g in/);
		settings.set('graphBehind', GraphBehind.Marked);
		expect(label()).toBeNull();

		// "Use this" puts it there from any choice; its way back leaves the setting alone.
		settings.set('graphBehind', GraphBehind.Off);
		expect(await drive(markShot(older.id, true))).toBe(true);
		await settle();
		expect(settings.current.graphBehind).toBe(GraphBehind.Marked);
		expect(label()).toContain('41.0 g');

		// The choice, from the label.
		host.querySelector<HTMLButtonElement>('.behind')!.click();
		flushSync();
		const options = () => [...document.querySelectorAll<HTMLButtonElement>('.behind-option')];
		expect(options().map((o) => o.getAttribute('aria-pressed'))).toEqual(['true', 'false', 'false']);
		options()[1].click();
		expect(label()).toContain('32.0 g');
		expect(settings.current.graphBehind).toBe(GraphBehind.Last);

		// A shot keeps what it started with, whatever is saved meanwhile.
		await start();
		expect(app.state.current.shotInProgress).toBe(true);
		await save(own(4, 29, 0));
		expect(label()).toContain('32.0 g');
		settings.set('graphBehind', GraphBehind.Marked);
		expect(label()).toContain('41.0 g');
		settings.set('graphBehind', GraphBehind.Off);
		expect(label()).toBeNull();
		settings.set('graphBehind', GraphBehind.Last);
		await stop();
		expect(app.state.current.shotInProgress).toBe(false);
		expect(label()).toContain('32.0 g');

		// A replay's shot on the graph has none behind it.
		app.replayOnGraph = true;
		expect(label()).toBeNull();

		// The next one starts with the newest, the last shot still on the graph.
		expect(app.state.current.shotTelemetry.length).toBeGreaterThan(0);
		await start();
		expect(label()).not.toBeNull();
		expect(label()).not.toContain('32.0 g');
		await stop();

		// The ready graph, for another profile, another coffee and back.
		app.state.patch({ shotTelemetry: [] });
		profiles.save({ ...blankProfile(), id: 'profile:other', name: 'Other example' });
		await brew('profile:other');
		expect(label()).toContain('27.0 g');
		const beans = getBeanStore();
		beans.upsertBean({ ...blankBean('bean:sample'), name: 'Sample Lot' });
		beans.setActiveBean('bean:sample');
		await settle();
		expect(label()).toBeNull();
		beans.setActiveBean(null);
		await settle();
		expect(label()).toContain('27.0 g');

		// Deleted: gone from behind the graph too.
		store.delete(other.id);
		await settle();
		expect(label()).toBeNull();
		await brew('profile:example');
		expect(label()).not.toBeNull();

		// A pour-over has none.
		getRecipeStore().putDoc({ v: 1, id: 'recipe:pour', name: 'Example pour-over', createdAt: 1, updatedAt: 1, steps: [{ id: 's_pour0001', kind: 'pour', waterG: 50 }] } as never);
		getBrewSelectionStore().pickRecipe('recipe:pour');
		await settle();
		expect(label()).toBeNull();
	} finally {
		stopLive();
		settings.set('graphBehind', GraphBehind.Off);
		close();
	}
}, 60_000);
