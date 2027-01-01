/** "Use this" on a saved shot, its marked state and its way back. */
import '#lib/testing/dom-stubs.js';
import { afterEach, beforeAll, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { StoredShot } from '#lib/history/index.js';
import { initTestWasm } from '#lib/testing/test-init.js';
import { realSamples, realShot } from '#lib/testing/real-shots.js';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import ShotDetail from './ShotDetail.svelte';

const { phoneLayout } = vi.hoisted(() => ({ phoneLayout: { current: false } }));
vi.mock('#lib/shell/phone.svelte.js', () => ({ phoneLayout }));
Element.prototype.animate = vi.fn(() => ({ cancel: vi.fn(), finish: vi.fn() }) as unknown as Animation);
beforeAll(initTestWasm);

let host: ReturnType<typeof mount> | null = null;
afterEach(() => {
	if (host) unmount(host);
	host = null;
	document.body.innerHTML = '';
});

const saved = (over: Partial<StoredShot> = {}): StoredShot => ({
	...realShot(1, realSamples(60, 1)),
	profileId: 'profile:example',
	profileName: 'Adaptive v2',
	bean: { beanId: 'bean:a', name: 'Sample Lot', roasterName: 'Example Roaster', roastedOn: null, tags: [] } as unknown as StoredShot['bean'],
	...over
});
function show(shot: StoredShot, props: object) {
	host = mount(WithAppContext, { target: document.body, props: { app: null, component: ShotDetail, props: { shot, ...props } } });
	flushSync();
}
const row = () => document.querySelector('[data-testid="shot-to-match"]');
const button = () => row()!.querySelector('button')!;

it.each([false, true])('offers it, and takes one tap at a time (phone: %s)', async (phone) => {
	phoneLayout.current = phone;
	let done!: () => void;
	const onUseChange = vi.fn(() => new Promise<void>((r) => (done = r)));
	const shot = saved();
	show(shot, { onUseChange });
	await vi.waitFor(() => expect(row()).not.toBeNull());
	expect(row()!.textContent).toContain('Shown behind the graph next time you brew this coffee with this profile');
	expect(button().textContent?.trim()).toBe('Use this');
	expect(button().getAttribute('aria-pressed')).toBe('false');
	expect(button().getAttribute('aria-label')).toBe('Use this as the shot to match');
	button().click();
	button().click();
	expect(onUseChange).toHaveBeenCalledTimes(1);
	expect(onUseChange).toHaveBeenCalledWith(shot.id, true);
	done();
	await vi.waitFor(() => expect(button().getAttribute('aria-disabled')).toBe('false'));
	button().click();
	expect(onUseChange).toHaveBeenCalledTimes(2);
});

it.each([false, true])('a marked shot says what it is for, and a tap undoes it (phone: %s)', async (phone) => {
	phoneLayout.current = phone;
	const onUseChange = vi.fn(async () => {});
	const shot = saved();
	show(shot, { onUseChange, inUse: true });
	await vi.waitFor(() => expect(row()).not.toBeNull());
	expect(row()!.textContent).toContain('For Example Roaster · Sample Lot, Adaptive v2');
	expect(button().textContent?.trim()).toBe('In use');
	expect(button().getAttribute('aria-pressed')).toBe('true');
	button().click();
	expect(onUseChange).toHaveBeenCalledWith(shot.id, false);
});

it('names the coffee as the library has it now', async () => {
	phoneLayout.current = false;
	show(saved(), { onUseChange: vi.fn(), inUse: true, liveCoffee: () => ({ name: 'Renamed Lot', roaster: 'Other Roaster' }) });
	await vi.waitFor(() => expect(row()).not.toBeNull());
	expect(row()!.textContent).toContain('For Other Roaster · Renamed Lot, Adaptive v2');
	expect(button().getAttribute('aria-label')).toBe('Stop using this as the shot to match');
});

it('is not there for a shot the core can’t match, or a history that keeps no marks', async () => {
	phoneLayout.current = false;
	for (const [shot, props] of [
		[saved({ profileId: null } as never), { onUseChange: vi.fn() }],
		[saved(), {}]
	] as const) {
		show(shot, props);
		await new Promise((r) => setTimeout(r, 50));
		flushSync();
		expect(row()).toBeNull();
		unmount(host!);
		host = null;
		document.body.innerHTML = '';
	}
});
