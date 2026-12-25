/** `writeZip`'s stored entries (#704): photos are written as they are. */

import { describe, expect, it } from 'vitest';
import { strToU8, unzipSync } from 'fflate';
import { writeZip } from './zip.js';

/** Each local file header's name, compression method and flags. */
function localHeaders(zip: Uint8Array): { name: string; method: number; flags: number }[] {
	const view = new DataView(zip.buffer, zip.byteOffset, zip.byteLength);
	const out: { name: string; method: number; flags: number }[] = [];
	let at = 0;
	while (at + 30 <= zip.length && view.getUint32(at, true) === 0x04034b50) {
		const flags = view.getUint16(at + 6, true);
		const method = view.getUint16(at + 8, true);
		const size = view.getUint32(at + 18, true);
		const nameLen = view.getUint16(at + 26, true);
		const extraLen = view.getUint16(at + 28, true);
		out.push({ name: new TextDecoder().decode(zip.subarray(at + 30, at + 30 + nameLen)), method, flags });
		at += 30 + nameLen + extraLen + size;
	}
	return out;
}

describe('writeZip', () => {
	it('stores the named entries and deflates the rest', async () => {
		const photo = new Uint8Array(4096).map((_, i) => (i * 7) & 0xff);
		const text = strToU8('x'.repeat(4096));
		const zip = await writeZip({ 'crema.jsonl': text, 'images/bean:a': photo }, new Set(['images/bean:a']));
		const headers = localHeaders(zip);
		// fflate writes an entry when it is ready, so their order in the file is
		// not ours; the directory's order is, and readers go by the names.
		expect(Object.fromEntries(headers.map((h) => [h.name, h.method]))).toEqual({
			'crema.jsonl': 8,
			'images/bean:a': 0
		});
		expect(headers).toHaveLength(2);
		// Sizes in the header, no data descriptor: Android's ZipInputStream
		// refuses a stored entry with one.
		expect(headers.every((h) => (h.flags & 0x08) === 0)).toBe(true);
		const back = unzipSync(zip);
		expect(Object.keys(back)).toEqual(['crema.jsonl', 'images/bean:a']);
		// Compared as plain arrays: jsdom's Uint8Array isn't fflate's.
		expect(Array.from(back['images/bean:a'])).toEqual(Array.from(photo));
		expect(Array.from(back['crema.jsonl'])).toEqual(Array.from(text));
	});
});
