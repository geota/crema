/** Recipes return with one reload, and the first visit's setup (#1343). */
import { vi } from 'vitest';
vi.hoisted(() => vi.stubEnv('VITE_RECIPE_BOOT', '1'));
const { staged } = vi.hoisted(() => ({ staged: { on: true } }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	stagedBootActive: () => staged.on
}));
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { rememberDevice } from '#lib/ble/launch-reconnect.js';
import { getHistoryStore } from '#lib/history/store.svelte.js';
import { CremaApp } from './app.svelte.js';
import { getCremaUiState, INITIAL_SNAPSHOT } from './ui-state.svelte.js';
import { firstVisit, RECIPES_RELOAD_KEY, RecipesReturn, SETUP_WAIT_MS, returnHolds, setUp, type ReturnHolds } from './recipes-return.svelte.js';

const FREE: ReturnHolds = { busy: false, linked: false, used: false };
let holds: ReturnHolds;
let ready: boolean;
const reload = vi.fn();
/** Two looks: the first one only sees that it is ready. */
const look = (r: RecipesReturn) => { r.check(); r.check(); };
const page = (storage?: Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>) => new RecipesReturn({ ready: () => ready, holds: () => holds, reload, ...(storage ? { storage } : {}) });

beforeEach(() => {
	holds = FREE;
	ready = true;
	staged.on = true;
	reload.mockClear();
	sessionStorage.clear();
	localStorage.clear();
});
afterEach(() => vi.useRealTimers());

describe('recipes return with one reload', () => {
	it('reloads by itself, once, when nothing holds it', () => {
		const r = page();
		ready = false;
		r.check();
		expect(reload).not.toHaveBeenCalled();
		ready = true;
		r.check();
		expect(reload, 'just opened: its notice comes first').not.toHaveBeenCalled();
		look(r);
		expect(reload).toHaveBeenCalledOnce();
		expect(r.offered).toBe(false);
	});

	it.each(['busy', 'linked'] as const)('waits while %s, says so, and goes by itself after', (what) => {
		const r = page();
		holds = { ...FREE, [what]: true };
		look(r);
		expect(reload).not.toHaveBeenCalled();
		expect(r.offered).toBe(true);
		holds = FREE;
		r.check();
		expect(reload).toHaveBeenCalledOnce();
	});

	it('the button reloads with a device connected, but not while something runs or is unsaved', () => {
		const r = page();
		holds = { busy: true, linked: true, used: true };
		expect(r.tap()).toBe(false);
		expect(reload).not.toHaveBeenCalled();
		holds = { busy: false, linked: true, used: true };
		expect(r.tap()).toBe(true);
		expect(reload).toHaveBeenCalledOnce();
	});

	it('never loops: a reload that brought no recipes only offers the next one, until they have started', () => {
		look(page());
		const second = page();
		look(second);
		expect(reload).toHaveBeenCalledOnce();
		expect(second.offered).toBe(true);
		page().started();
		look(page());
		expect(reload).toHaveBeenCalledTimes(2);
	});

	it.each([
		['refuses', () => { throw new Error('denied'); }],
		['forgets', () => {}]
	])('storage that %s the note: only the button reloads', (_, setItem) => {
		const r = page({ getItem: () => null, setItem, removeItem: () => {} });
		look(r);
		expect(reload).not.toHaveBeenCalled();
		expect(r.offered).toBe(true);
	});

	it('never reloads by itself once someone has used the page: only the button', () => {
		const r = page();
		holds = { ...FREE, used: true };
		look(r);
		look(r);
		expect(reload).not.toHaveBeenCalled();
		expect(r.offered).toBe(true);
		expect(r.tap()).toBe(true);
	});

});

describe('what holds the reload, from the app itself', () => {
	const app = new CremaApp(new Proxy({}, { get: () => async () => ({ events: [], commands: [] }) }) as never, null);
	const snapshot = getCremaUiState();
	afterEach(() => {
		snapshot.current = INITIAL_SNAPSHOT;
		app.scalePairing = null;
		vi.unstubAllGlobals();
	});

	it('nothing, in a page nobody touched with no device', () => {
		vi.stubGlobal('navigator', Object.assign(Object.create(navigator), { userActivation: { hasBeenActive: false } }));
		expect(returnHolds(app, true)).toEqual(FREE);
		expect(returnHolds(app, false).busy, 'a shot, steam or a flash').toBe(true);
	});

	it('each of the five devices, up or on its way', () => {
		const s = INITIAL_SNAPSHOT;
		const cases = [
			(state: never) => ({ de1State: state }),
			(state: never) => ({ scaleState: state }),
			(state: never) => ({ doseScale: { ...s.doseScale, state } }),
			(state: never) => ({ grinder: { ...s.grinder, state } }),
			(state: never) => ({ thermometer: { ...s.thermometer, state } })
		];
		for (const [i, make] of cases.entries()) {
			for (const state of ['connecting', 'ready', 'reconnecting']) {
				snapshot.current = { ...s, ...make(state as never) };
				expect(returnHolds(app, true).linked, `${i} ${state}`).toBe(true);
			}
			snapshot.current = { ...s, ...make('disconnected' as never) };
			expect(returnHolds(app, true).linked, `${i} disconnected`).toBe(false);
		}
	});

	it('a scale being paired, before its link says so', () => {
		app.scalePairing = { role: 'dose-scale', stage: 'connecting' };
		expect(returnHolds(app, true).linked).toBe(true);
	});

	it('a remembered device looked for at launch', async () => {
		rememberDevice('grinder', { id: 'grinder:example', name: 'Example grinder' });
		let found!: (d: BluetoothDevice[]) => void;
		const bluetooth = { getDevices: () => new Promise<BluetoothDevice[]>((r) => { found = r; }) } as unknown as Bluetooth;
		const run = app.reconnectLastOnLaunch(bluetooth);
		await vi.waitFor(() => expect(returnHolds(app, true).linked).toBe(true));
		found([]);
		await run;
		expect(returnHolds(app, true).linked).toBe(false);
	});

	it('a page someone used, and one that can’t say', () => {
		vi.stubGlobal('navigator', Object.assign(Object.create(navigator), { userActivation: { hasBeenActive: true } }));
		expect(returnHolds(app, true).used).toBe(true);
		vi.stubGlobal('navigator', Object.assign(Object.create(navigator), { userActivation: undefined }));
		expect(returnHolds(app, true).used).toBe(true);
	});

	it('a history write or a removal on its way', () => {
		const writing = vi.spyOn(getHistoryStore(), 'writing', 'get').mockReturnValue(true);
		expect(returnHolds(app, true).busy).toBe(true);
		writing.mockRestore();
		expect(returnHolds(app, true).busy).toBe(false);
	});
});

describe('the first visit', () => {
	const NEW = { coreError: null, elsewhere: false, admission: 'ordinary' as const };

	it('is one with no history of any kind, on a screen of the app', () => {
		vi.stubGlobal('navigator', Object.assign(Object.create(navigator), { serviceWorker: {} }));
		try {
			expect(firstVisit(NEW, '/')).toBe(true);
			expect(firstVisit(NEW, '/privacy')).toBe(false);
			expect(firstVisit(NEW, '/auth/visualizer/callback')).toBe(false);
			expect(firstVisit({ ...NEW, admission: 'recipes' }, '/')).toBe(false);
			expect(firstVisit({ ...NEW, elsewhere: true }, '/')).toBe(false);
			expect(firstVisit({ ...NEW, coreError: 'no core' }, '/')).toBe(false);
			staged.on = false;
			expect(firstVisit(NEW, '/'), 'a browser that can’t run the database').toBe(false);
			staged.on = true;
			localStorage.setItem('crema.history.v2', '[]');
			expect(firstVisit(NEW, '/')).toBe(false);
			localStorage.clear();
			localStorage.setItem('crema.history.store', '{"state":"done","at":1,"rows":0}');
			expect(firstVisit(NEW, '/')).toBe(false);
		} finally { vi.unstubAllGlobals(); }
	});

	it('reloads once the next start can move, and only once', async () => {
		const opening = { try: async () => false, nextStartMoves: async () => true };
		expect(await setUp(opening, page())).toBe(true);
		expect(reload).toHaveBeenCalledOnce();
		expect(sessionStorage.getItem(RECIPES_RELOAD_KEY)).not.toBeNull();
		expect(await setUp(opening, page())).toBe(false);
		expect(reload).toHaveBeenCalledOnce();
	});

	it('does not wait where a reload can’t help', async () => {
		expect(await setUp({ try: async () => false, nextStartMoves: async () => false }, page())).toBe(false);
		expect(reload).not.toHaveBeenCalled();
	});

	it('waits no longer than its limit, and a late answer reloads nothing', async () => {
		vi.useFakeTimers();
		let moves!: (yes: boolean) => void;
		const done = setUp({ try: async () => false, nextStartMoves: () => new Promise((r) => { moves = r; }) }, page());
		await vi.advanceTimersByTimeAsync(SETUP_WAIT_MS);
		expect(await done).toBe(false);
		moves(true);
		await vi.advanceTimersByTimeAsync(1);
		expect(reload).not.toHaveBeenCalled();
	});
});
