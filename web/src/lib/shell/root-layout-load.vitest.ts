/**
 * The root layout's load must survive a wasm core that fails to load (review
 * 03 P3-7): Kit's root error page re-runs the root layout, so a rejection
 * there ends on Kit's unstyled fallback page instead of CoreLoadFailed.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';

const { loadCore, holdWriter } = vi.hoisted(() => ({ loadCore: vi.fn(), holdWriter: vi.fn() }));

// Partial mock: only `loadCore` fails; the rest of the module (enums such as
// `CalTarget` that the layout's import graph reaches) stays real.
vi.mock('#lib/core/index.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/core/index.js')>()),
	loadCore
}));

vi.mock('#lib/history-db/recipe-capture.js', () => ({ holdOrdinaryRecipeWriter: holdWriter }));

beforeEach(() => {
	vi.resetModules();
	localStorage.clear();
	loadCore.mockReset().mockRejectedValue(new Error('WebAssembly.instantiate(): network error'));
	holdWriter.mockReset().mockResolvedValue(() => {});
});

describe('root +layout.ts load', () => {
	it('resolves with the core error instead of rejecting', async () => {
		const errorLog = vi.spyOn(console, 'error').mockImplementation(() => {});
		const mod = await import('../../routes/+layout.ts');
		// The load ignores its Kit event; call it bare.
		const data = await (mod.load as unknown as () => Promise<{ coreError: string | null }>)();
		expect(data.coreError).toContain('network error');
		expect(errorLog).toHaveBeenCalled();
		errorLog.mockRestore();
	});

	it.each(['admission', 'wasm'] as const)('removes obsolete credential fields despite %s failure', async (failure) => {
		const key = 'crema.beans.sync.v1';
		const metadata = { lastSyncAt: 123, premium: true };
		localStorage.setItem(key, JSON.stringify({ ...metadata, username: 'placeholder-user', password: 'placeholder-secret' }));
		const errorLog = vi.spyOn(console, 'error').mockImplementation(() => {});
		const release = vi.fn();
		holdWriter.mockImplementation(async () => {
			// Cleanup must already have happened even if admission is blocked.
			expect(JSON.parse(localStorage.getItem(key)!)).toEqual(metadata);
			if (failure === 'admission') throw new Error('writer admission failed');
			return release;
		});
		try {
			const mod = await import('../../routes/+layout.ts');
			const data = await (mod.load as unknown as () => Promise<{ coreError: string | null }>)();
			expect(data.coreError).toContain(failure === 'admission' ? 'writer admission failed' : 'network error');
			expect(JSON.parse(localStorage.getItem(key)!)).toEqual(metadata);
			expect(loadCore).toHaveBeenCalledTimes(failure === 'wasm' ? 1 : 0);
			expect(release).toHaveBeenCalledTimes(failure === 'wasm' ? 1 : 0);
		} finally { errorLog.mockRestore(); }
	});
});
