/**
 * "Keep screen on" (#615): the layout's wake lock is the core's
 * `holds_screen`. Every vector in the shared file
 * (core/de1-domain/tests/fixtures/conformance/holds_screen.json) goes
 * through the adapter the layout calls, and a lock the browser grants is
 * taken and given back as the answer changes.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import type { ScreenHoldInput } from '#lib/core/crema-core.js';
import { holdsScreen } from './wake-lock';

interface Vector {
	name: string;
	input: ScreenHoldInput;
	expected: boolean;
}
const VECTORS = (
	JSON.parse(
		readFileSync(
			resolve(process.cwd(), '../core/de1-domain/tests/fixtures/conformance/holds_screen.json'),
			'utf8'
		)
	) as { cases: Vector[] }
).cases;

afterEach(() => {
	vi.unstubAllGlobals();
});

describe('holdsScreen', () => {
	it('answers every vector as the core does', () => {
		expect(VECTORS.length).toBeGreaterThan(0);
		for (const v of VECTORS) expect(holdsScreen(v.input), v.name).toBe(v.expected);
	});

	it('holds nothing when the core refuses the input', () => {
		expect(holdsScreen({ idleHoldsScreen: true } as unknown as ScreenHoldInput)).toBe(false);
	});
});

describe('setScreenWakeLock', () => {
	it('takes the lock while held and releases it when not', async () => {
		const release = vi.fn(async () => undefined);
		const request = vi.fn(async () => ({ release, addEventListener: () => undefined }));
		vi.stubGlobal('navigator', { ...navigator, wakeLock: { request } });
		// A fresh module, so `wakeLockSupported` sees the stubbed API.
		vi.resetModules();
		const { setScreenWakeLock } = await import('./wake-lock');
		setScreenWakeLock(true);
		await vi.waitFor(() => expect(request).toHaveBeenCalledWith('screen'));
		await new Promise((r) => setTimeout(r, 0));
		setScreenWakeLock(true);
		expect(request).toHaveBeenCalledTimes(1);
		setScreenWakeLock(false);
		expect(release).toHaveBeenCalledTimes(1);
	});

	it('releases a late grant after the hold expires, without duplicate requests', async () => {
		const release = vi.fn(async () => undefined);
		let grant!: (value: unknown) => void;
		const request = vi.fn(() => new Promise((resolve) => { grant = resolve; }));
		vi.stubGlobal('navigator', { ...navigator, wakeLock: { request } });
		vi.resetModules();
		const { setScreenWakeLock } = await import('./wake-lock');
		setScreenWakeLock(true);
		setScreenWakeLock(true);
		expect(request).toHaveBeenCalledTimes(1);
		setScreenWakeLock(false);
		grant({ release, addEventListener: () => undefined });
		await vi.waitFor(() => expect(release).toHaveBeenCalledTimes(1));
	});

	it('discards a late grant if the browser has become hidden', async () => {
		const release = vi.fn(async () => undefined);
		let grant!: (value: unknown) => void;
		const request = vi.fn(() => new Promise((resolve) => { grant = resolve; }));
		vi.stubGlobal('navigator', { ...navigator, wakeLock: { request } });
		const visibility = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
		try {
			vi.resetModules();
			const { setScreenWakeLock } = await import('./wake-lock');
			setScreenWakeLock(true);
			visibility.mockReturnValue('hidden');
			grant({ release, addEventListener: () => undefined });
			await vi.waitFor(() => expect(release).toHaveBeenCalledTimes(1));
		} finally {
			visibility.mockRestore();
		}
	});

	it('retries once if a visibility return coalesced into a rejected earlier request', async () => {
		let reject!: (reason: Error) => void;
		const request = vi.fn()
			.mockImplementationOnce(() => new Promise((_resolve, fail) => { reject = fail; }))
			.mockRejectedValue(new Error('not allowed'));
		vi.stubGlobal('navigator', { ...navigator, wakeLock: { request } });
		const visibility = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
		try {
			vi.resetModules();
			const { setScreenWakeLock } = await import('./wake-lock');
			setScreenWakeLock(true);
			visibility.mockReturnValue('hidden');
			setScreenWakeLock(false);
			visibility.mockReturnValue('visible');
			setScreenWakeLock(true);
			setScreenWakeLock(true);
			expect(request).toHaveBeenCalledTimes(1);
			reject(new Error('old request rejected'));
			await vi.waitFor(() => expect(request).toHaveBeenCalledTimes(2));
			await new Promise((r) => setTimeout(r, 0));
			expect(request).toHaveBeenCalledTimes(2);
		} finally {
			visibility.mockRestore();
		}
	});

	it('retries a released grant after a new policy requests a hold', async () => {
		let grant!: (value: unknown) => void;
		const release = vi.fn(async () => undefined);
		const request = vi.fn()
			.mockImplementationOnce(() => new Promise((resolve) => { grant = resolve; }))
			.mockResolvedValue({ released: false, release, addEventListener: () => undefined });
		vi.stubGlobal('navigator', { ...navigator, wakeLock: { request } });
		vi.resetModules();
		const { setScreenWakeLock } = await import('./wake-lock');
		setScreenWakeLock(true);
		setScreenWakeLock(false);
		setScreenWakeLock(true);
		grant({ released: true, release: vi.fn(), addEventListener: () => undefined });
		await vi.waitFor(() => expect(request).toHaveBeenCalledTimes(2));
		await new Promise((r) => setTimeout(r, 0));
		setScreenWakeLock(false);
		expect(release).toHaveBeenCalledTimes(1);
	});

	it('does not retry an ordinary refusal or repeated active snapshot while pending', async () => {
		let reject!: (reason: Error) => void;
		const request = vi.fn(() => new Promise((_resolve, fail) => { reject = fail; }));
		vi.stubGlobal('navigator', { ...navigator, wakeLock: { request } });
		vi.resetModules();
		const { setScreenWakeLock } = await import('./wake-lock');
		setScreenWakeLock(true);
		setScreenWakeLock(true);
		reject(new Error('not allowed'));
		await new Promise((r) => setTimeout(r, 0));
		expect(request).toHaveBeenCalledTimes(1);
	});

	it('does not retry a coalesced request after the new hold is withdrawn', async () => {
		let reject!: (reason: Error) => void;
		const request = vi.fn(() => new Promise((_resolve, fail) => { reject = fail; }));
		vi.stubGlobal('navigator', { ...navigator, wakeLock: { request } });
		vi.resetModules();
		const { setScreenWakeLock } = await import('./wake-lock');
		setScreenWakeLock(true);
		setScreenWakeLock(false);
		setScreenWakeLock(true);
		setScreenWakeLock(false);
		reject(new Error('old request rejected'));
		await new Promise((r) => setTimeout(r, 0));
		expect(request).toHaveBeenCalledTimes(1);
	});
});
