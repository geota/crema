/** Recipes return with one reload, and the first visit's setup (#1343). */
import { vi } from 'vitest';
vi.hoisted(() => vi.stubEnv('VITE_RECIPE_BOOT', '1'));
const { staged } = vi.hoisted(() => ({ staged: { on: true } }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	stagedBootActive: () => staged.on
}));
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { firstVisit, RECIPES_RELOAD_KEY, RecipesReturn, SETUP_WAIT_MS, setUp, somethingOpen, type ReturnHolds } from './recipes-return.svelte.js';

const FREE: ReturnHolds = { busy: false, linked: false, open: false };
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

	it.each(['busy', 'linked', 'open'] as const)('waits while %s, says so, and goes by itself after', (what) => {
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
		holds = { busy: true, linked: true, open: false };
		expect(r.tap()).toBe(false);
		expect(reload).not.toHaveBeenCalled();
		holds = { busy: false, linked: true, open: true };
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

	it('something is open: a dialog, a field in use, a notice, an editor or Settings', () => {
		const doc = document.implementation.createHTMLDocument();
		expect(somethingOpen('/history', 0, doc)).toBe(false);
		expect(somethingOpen('/history', 1, doc)).toBe(true);
		for (const route of ['/settings', '/beans/[id]/edit', '/auth/visualizer/callback', null]) expect(somethingOpen(route, 0, doc)).toBe(true);
		doc.body.innerHTML = '<div role="dialog" inert></div>';
		expect(somethingOpen('/', 0, doc), 'a closed sheet').toBe(false);
		doc.body.innerHTML = '<div role="dialog"></div>';
		expect(somethingOpen('/', 0, doc)).toBe(true);
		const field = document.body.appendChild(document.createElement('input'));
		expect(somethingOpen('/', 0)).toBe(false);
		field.focus();
		expect(somethingOpen('/', 0)).toBe(true);
		field.remove();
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
