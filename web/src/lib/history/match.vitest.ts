import { beforeEach, expect, it, vi } from 'vitest';

const calls = vi.hoisted(() => ({ live: true, mark: vi.fn(), pin: vi.fn(), inStore: true, error: vi.fn() }));
vi.mock('./live.svelte', () => ({ historyLiveSent: async () => calls.live }));
vi.mock('./store.svelte', () => ({ getHistoryStore: () => ({ markToMatch: calls.mark, setPinned: calls.pin, unpinsInStore: () => calls.inStore }) }));
vi.mock('#lib/components/shared/toast.svelte.js', () => ({ toast: { error: calls.error } }));
const { markShot, pinShot } = await import('./match');

beforeEach(() => {
	calls.live = calls.inStore = true;
	for (const f of [calls.mark, calls.pin, calls.error]) f.mockReset();
	vi.spyOn(console, 'warn').mockImplementation(() => {});
});

it('marks once the live bags are in, and says when it failed', async () => {
	expect(await markShot('a', true)).toBe(true);
	expect(calls.mark).toHaveBeenCalledWith('a', true);
	expect(calls.error).not.toHaveBeenCalled();
	calls.live = false;
	expect(await markShot('a', true)).toBe(false);
	expect(calls.mark).toHaveBeenCalledTimes(1);
	calls.live = true;
	calls.mark.mockRejectedValue(new Error('full'));
	expect(await markShot('a', false)).toBe(false);
	expect(calls.error).toHaveBeenCalledTimes(2);
});

it('says when a shot stays pinned', async () => {
	calls.pin.mockResolvedValueOnce(true).mockResolvedValueOnce(false);
	await pinShot('a', false);
	expect(calls.error).not.toHaveBeenCalled();
	await pinShot('a', false);
	expect(calls.error).toHaveBeenCalledTimes(1);

	// Without the live bags nothing is unpinned in history.db; a pin and the older storage don't need them.
	calls.live = false;
	calls.pin.mockReset().mockResolvedValue(true);
	await pinShot('a', false);
	expect(calls.pin).not.toHaveBeenCalled();
	expect(calls.error).toHaveBeenCalledTimes(2);
	await pinShot('a', true);
	calls.inStore = false;
	await pinShot('a', false);
	expect(calls.pin).toHaveBeenCalledTimes(2);
	expect(calls.error).toHaveBeenCalledTimes(2);
});
