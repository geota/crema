/**
 * `#lib/firmware/source` + `power` — the runtime firmware source and the
 * power precondition. Validation runs through the real wasm manifest check.
 */

import { beforeAll, describe, expect, it } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import { FirmwareChannel, FirmwareLabel } from '#lib/core/crema-core.js';
import { downloadFirmwareImage, imageProblem, offeredFirmware, verifyImageFor } from './source';
import { powerOk } from './power';

beforeAll(initTestWasm);

describe('offeredFirmware', () => {
	it("lists Decent's 1333 and 1358, then 1359 from Decenza's repository", () => {
		const m = offeredFirmware();
		expect(m.map((a) => [a.build, a.label, a.channel])).toEqual([
			[1333, FirmwareLabel.Older, FirmwareChannel.Stable],
			[1358, FirmwareLabel.Stable, FirmwareChannel.Nightly],
			[1359, FirmwareLabel.NightlyDecenza, FirmwareChannel.NightlyDecenza]
		]);
		expect(m[2].channels).toEqual([FirmwareChannel.NightlyDecenza]);
		expect(m[2].urls).toEqual([
			'https://raw.githubusercontent.com/Kulitorum/Decenza/6f81941bd808dd9630c3f4db40572bf788603724/resources/firmware/de1/de1-1359.bin'
		]);
		expect(m[1].urls[0]).toBe(
			'https://fast.decentespresso.com/download/sync/de1nightly/fw/bootfwupdate.dat'
		);
		expect(m[1].chunkCount).toBe(28_992);
	});
});

describe('verifyImageFor', () => {
	const nightly = () => offeredFirmware()[1];

	it('refuses a foreign file with a plain reason', () => {
		const v = verifyImageFor(nightly(), new Uint8Array(4096).fill(0x42));
		expect(v.ok).toBe(false);
		if (!v.ok) expect(v.problem).toContain("isn't DE1 firmware");
	});

	it('refuses an unpinned DE1 image, naming its build', () => {
		const img = new Uint8Array(463_872).fill(0xa5);
		const dv = new DataView(img.buffer);
		dv.setUint32(4, 0xde100001, true);
		dv.setUint32(8, 1358, true);
		const v = verifyImageFor(nightly(), img);
		expect(v.ok).toBe(false);
		if (!v.ok) expect(v.problem).toContain('build 1358');
	});

	it('refuses a Bengle image', () => {
		const img = new Uint8Array(1024);
		new DataView(img.buffer).setUint32(4, 0xbe1c0001, true);
		const v = verifyImageFor(nightly(), img);
		expect(v).toMatchObject({ ok: false, problem: 'This is Bengle firmware. Crema only updates classic DE1 machines.' });
	});

	it('maps every error type to copy', () => {
		expect(imageProblem({ ok: false, byteLength: 3, sha256: '', error: { type: 'TooShort', content: { length: 3 } } }, nightly().channel)).toContain('too small');
	});
});

describe('downloadFirmwareImage', () => {
	it('reports "blocked" when the browser refuses the request (CORS)', async () => {
		const fetchFn = (async () => {
			throw new TypeError('Failed to fetch');
		}) as unknown as typeof fetch;
		const r = await downloadFirmwareImage(offeredFirmware()[0], fetchFn);
		expect(r).toEqual({ kind: 'blocked', detail: 'Failed to fetch' });
	});

	it('rejects a downloaded file that does not match the manifest', async () => {
		const fetchFn = (async () =>
			new Response(new Uint8Array(4096).fill(1))) as unknown as typeof fetch;
		const r = await downloadFirmwareImage(offeredFirmware()[0], fetchFn);
		expect(r.kind).toBe('rejected');
	});

	it('tries the next official URL after an HTTP error', async () => {
		const seen: string[] = [];
		const fetchFn = (async (url: string) => {
			seen.push(url);
			return new Response('nope', { status: 503 });
		}) as unknown as typeof fetch;
		const r = await downloadFirmwareImage(offeredFirmware()[0], fetchFn);
		expect(seen).toEqual(offeredFirmware()[0].urls);
		expect(r).toEqual({ kind: 'blocked', detail: 'HTTP 503' });
	});

	it('says when 1359 is gone or out of reach, with no file to pick by hand', async () => {
		const wanted = offeredFirmware()[2];
		const answer = (f: () => Promise<Response>) =>
			downloadFirmwareImage(wanted, f as unknown as typeof fetch);
		expect(await answer(async () => new Response('404: Not Found', { status: 404 }))).toEqual({
			kind: 'rejected',
			problem: "Decenza's GitHub no longer has the file for build 1359. Nothing was written to your DE1."
		});
		expect(
			await answer(async () => {
				throw new TypeError('Failed to fetch');
			})
		).toEqual({
			kind: 'rejected',
			problem: "Couldn't download the firmware from Decenza's GitHub (Failed to fetch). Nothing was written to your DE1."
		});
	});

	it("never says that Decent serves 1359's file", async () => {
		const wanted = offeredFirmware()[2];
		const huge = (async () =>
			new Response('x', { headers: { 'content-length': '99999999' } })) as unknown as typeof fetch;
		expect(await downloadFirmwareImage(wanted, huge)).toEqual({
			kind: 'rejected',
			problem: "Decenza's GitHub is serving a file far too large to be DE1 firmware."
		});
		const foreign = verifyImageFor(wanted, new Uint8Array(4096).fill(0x42));
		expect(foreign).toMatchObject({ ok: false, problem: "This file isn't DE1 firmware." });
	});

	it('accepts the real 1359 when available (CREMA_FIRMWARE_DIR)', async () => {
		const dir = process.env.CREMA_FIRMWARE_DIR;
		if (!dir) return;
		const { readFile } = await import('node:fs/promises');
		const bytes = new Uint8Array(await readFile(`${dir}/de1-1359.bin`));
		const fetchFn = (async () => new Response(bytes)) as unknown as typeof fetch;
		expect((await downloadFirmwareImage(offeredFirmware()[2], fetchFn)).kind).toBe('ok');
	});

	it('accepts the real file when available (CREMA_FIRMWARE_DIR)', async () => {
		const dir = process.env.CREMA_FIRMWARE_DIR;
		if (!dir) return;
		const { readFile } = await import('node:fs/promises');
		const bytes = new Uint8Array(await readFile(`${dir}/de1plus.dat`));
		const fetchFn = (async () => new Response(bytes)) as unknown as typeof fetch;
		const r = await downloadFirmwareImage(offeredFirmware()[0], fetchFn);
		expect(r.kind).toBe('ok');
	});
});

describe('powerOk', () => {
	it('charging, or at least 50 %, or no battery API', () => {
		expect(powerOk(null)).toBe(true);
		expect(powerOk({ level: 0.2, charging: true })).toBe(true);
		expect(powerOk({ level: 0.5, charging: false })).toBe(true);
		expect(powerOk({ level: 0.49, charging: false })).toBe(false);
	});
});
