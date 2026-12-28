/**
 * One pinned image in place of another. Both are good firmware, so only their
 * ids tell them apart: the file must be the build picked, and a download that
 * was left behind must never change what the confirm step shows or starts.
 *
 * No firmware is in the repo, so the core's validation is stood in for here:
 * the first byte says which pinned image the bytes are.
 */

import { beforeAll, describe, expect, it, vi } from 'vitest';
import type { FirmwareArtifact } from '#lib/core/index.js';
import { initTestWasm } from '#lib/testing/test-init.js';
import { FirmwareUpdateController, type FirmwareUpdateDeps } from './firmware-update.svelte';
import { offeredFirmware, verifyImageFor } from './source';

vi.mock('#lib/wasm/de1_wasm.js', async (original) => {
	const wasm = await original<typeof import('#lib/wasm/de1_wasm.js')>();
	return {
		...wasm,
		validateFirmwareImage: (image: Uint8Array) =>
			JSON.stringify({ ok: true, artifact: JSON.parse(wasm.offeredFirmware())[image[0]], byteLength: image.length, sha256: '' })
	};
});

beforeAll(initTestWasm);

const NIGHTLY = 1;
const DECENZA = 2;
const bytesOf = (which: number) => new Uint8Array([which, 7, 7, 7]);
const idOf = (which: number) => (offeredFirmware()[which] as FirmwareArtifact).id;

/** A flow whose downloads answer when the test says so. */
function rig() {
	const downloads: ((which: number) => void)[] = [];
	const step = async () => ({ actions: [] });
	const start = vi.fn(step);
	const core = new Proxy({}, { get: (_t, k) => (k === 'firmwareFlashBlockers' ? async () => [] : k === 'firmwareFlashStart' ? start : step) });
	const flow = new FirmwareUpdateController({
		core,
		io: { addLinkListener: () => () => undefined, setFwMapListener: () => undefined, setExclusive: () => undefined, subscribeFwMap: async () => undefined },
		conditions: async () => ({ connected: true, ready: true, guidedBrewActive: false, powerOk: true }),
		installedBuild: () => 1333,
		log: () => undefined,
		keepAlive: { set: () => undefined },
		store: null,
		fetchFn: () => new Promise<Response>((r) => downloads.push((which) => r(new Response(bytesOf(which)))))
	} as unknown as FirmwareUpdateDeps);
	return { flow, downloads, start };
}
const settled = () => new Promise((r) => setTimeout(r, 0));

describe('a valid image of another build', () => {
	it.each([[NIGHTLY, DECENZA], [DECENZA, NIGHTLY]])('is refused for the one picked (%i, given %i)', (picked, given) => {
		const [wanted, other] = [offeredFirmware()[picked], offeredFirmware()[given]];
		const v = verifyImageFor(wanted, bytesOf(given));
		expect(v.ok).toBe(false);
		if (!v.ok) expect(v.problem).toContain(`This file is build ${other.build}, not build ${wanted.build}.`);
		expect(verifyImageFor(wanted, bytesOf(picked)).ok).toBe(true);
	});
});

describe('a download left behind', () => {
	it.each([[NIGHTLY, DECENZA], [DECENZA, NIGHTLY]])('never reaches the reopened flow (%i, then %i)', async (first, second) => {
		const { flow, downloads, start } = rig();
		await flow.open();
		flow.select(idOf(first));
		const late = flow.fetchImage();
		await flow.close();
		await flow.open();
		downloads[0](first);
		await late;
		expect([flow.step, flow.verified, flow.downloading]).toEqual(['warning', null, false]);

		// Nor one that lands while the next is on its way, or after it.
		flow.select(idOf(first));
		const older = flow.fetchImage();
		await flow.close();
		await flow.open();
		flow.select(idOf(second));
		const newer = flow.fetchImage();
		downloads[1](first);
		await older;
		expect([flow.step, flow.verified, flow.downloading]).toEqual(['source', null, true]);
		downloads[2](second);
		await newer;
		expect(flow.step).toBe('confirm');
		expect([flow.verified?.artifact.id, flow.verified?.image[0]]).toEqual([idOf(second), second]);

		await flow.startFlash(idOf(second));
		expect(start).toHaveBeenCalledWith(bytesOf(second), idOf(second), expect.anything(), expect.anything());
		flow.dispose();
	});

	it('never brings a closed flow back', async () => {
		const { flow, downloads } = rig();
		await flow.open();
		const late = flow.fetchImage();
		await flow.close();
		downloads[0](NIGHTLY);
		await late;
		await settled();
		expect([flow.step, flow.verified]).toEqual(['closed', null]);
	});

	it('a file read by hand that ends after the flow was reopened is dropped too', async () => {
		const { flow } = rig();
		await flow.open();
		flow.select(idOf(DECENZA));
		let read: (b: ArrayBuffer) => void = () => undefined;
		const late = flow.useFile({ size: 4, arrayBuffer: () => new Promise<ArrayBuffer>((r) => (read = r)) } as Blob);
		await flow.close();
		await flow.open();
		read(bytesOf(DECENZA).buffer as ArrayBuffer);
		await late;
		expect([flow.step, flow.verified]).toEqual(['warning', null]);
	});

	it('closing during the last checks of a start stops it', async () => {
		const { flow, downloads, start } = rig();
		await flow.open();
		const got = flow.fetchImage();
		downloads[0](NIGHTLY);
		await got;
		const starting = flow.startFlash(idOf(NIGHTLY));
		await flow.close();
		await starting;
		expect(start).not.toHaveBeenCalled();
		expect(flow.step).toBe('closed');
	});
});
