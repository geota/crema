/**
 * `#lib/firmware/source.js` — where a firmware image comes from on the web.
 *
 * Crema never bundles firmware. The image is fetched at runtime from Decent's
 * own update channel (`fast.decentespresso.com/download/sync/<channel>/fw/
 * bootfwupdate.dat`, the file de1app syncs — `de1plus/updater.tcl:969`), or for
 * build 1359 from Decenza's public GitHub repository, and must match the core's
 * pinned manifest byte for byte before it can be flashed.
 *
 * Decent's server sends no `Access-Control-Allow-Origin` header (probed
 * 2026-10-11), so a browser `fetch` from crema's origin is normally refused.
 * Crema does not proxy the file through anyone else: the fallback is to open
 * the official URL (the browser downloads it) and have the user pick the
 * downloaded file, which is validated exactly like a fetched one. GitHub does
 * send the header, so a failed 1359 download has no such fallback.
 */

import { offeredFirmware as offeredFirmwareJson, preselectedFirmware, validateFirmwareImage } from '#lib/wasm/de1_wasm.js';
import { FirmwareChannel, type FirmwareArtifact, type FirmwareImageCheck } from '#lib/core/index.js';
import { serverName } from './flash-copy';

/** The images the updater lists. The core decides which; nothing is filtered here. */
export function offeredFirmware(): FirmwareArtifact[] {
	return JSON.parse(offeredFirmwareJson()) as FirmwareArtifact[];
}

/** The id of the image to select on opening, for the installed build (`null` = not read). */
export function preselectedFirmwareId(installed: number | null): string | null {
	return preselectedFirmware(installed ?? undefined) ?? null;
}

/** Validate bytes against the manifest (the core's `validate_firmware_image`). */
export function checkFirmwareImage(bytes: Uint8Array): FirmwareImageCheck {
	return JSON.parse(validateFirmwareImage(bytes)) as FirmwareImageCheck;
}

export type ImageVerdict =
	| { ok: true; image: Uint8Array; check: FirmwareImageCheck }
	| { ok: false; problem: string; check: FirmwareImageCheck | null };

/** Validate `bytes` as the image the user chose (`wanted`). */
export function verifyImageFor(wanted: FirmwareArtifact, bytes: Uint8Array): ImageVerdict {
	const check = checkFirmwareImage(bytes);
	if (!check.ok || check.artifact == null) {
		return { ok: false, problem: imageProblem(check, wanted.channel), check };
	}
	if (check.artifact.id !== wanted.id) {
		return {
			ok: false,
			problem: `This file is build ${check.artifact.build}, not build ${wanted.build}. Choose the build you picked, or go back and pick build ${check.artifact.build}.`,
			check
		};
	}
	return { ok: true, image: bytes, check };
}

/** Plain-English reason a file was refused, for an image from `channel`. */
export function imageProblem(check: FirmwareImageCheck, channel: FirmwareChannel): string {
	const e = check.error;
	switch (e?.type) {
		case 'TooShort':
			return 'This file is too small to be DE1 firmware.';
		case 'BengleImage':
			return 'This is Bengle firmware. Crema only updates classic DE1 machines.';
		case 'NotADe1Image':
			return channel !== FirmwareChannel.NightlyDecenza
				? "This file isn't DE1 firmware. Use the bootfwupdate.dat file from Decent."
				: "This file isn't DE1 firmware.";
		case 'NotInManifest':
			return `This is DE1 build ${e.content.build}, but not a copy Crema has verified (it may be newer, or damaged). Crema only installs builds it knows byte for byte.`;
		case 'Malformed':
			return `This file failed a firmware check (${e.content.reason}).`;
		default:
			return 'This file could not be checked.';
	}
}

export type DownloadResult =
	| { kind: 'ok'; image: Uint8Array; check: FirmwareImageCheck }
	| { kind: 'rejected'; problem: string }
	| { kind: 'blocked'; detail: string };

/**
 * Try each pinned URL. `blocked` means the browser refused Decent's server
 * (CORS) or the network failed — fall back to the manual download.
 */
export async function downloadFirmwareImage(
	artifact: FirmwareArtifact,
	fetchFn: typeof fetch = fetch,
	onProgress?: (received: number, total: number) => void
): Promise<DownloadResult> {
	const server = serverName(artifact.channel);
	let detail = 'no URL';
	let gone = false;
	for (const url of artifact.urls) {
		let res: Response;
		try {
			res = await fetchFn(url, { mode: 'cors', cache: 'no-store', credentials: 'omit' });
		} catch (error) {
			detail = error instanceof Error ? error.message : String(error);
			continue;
		}
		if (!res.ok) {
			detail = `HTTP ${res.status}`;
			gone = res.status === 404 || res.status === 410;
			continue;
		}
		const declared = Number(res.headers.get('content-length') ?? '0');
		if (declared > artifact.byteLength * 2) {
			return { kind: 'rejected', problem: `${server} is serving a file far too large to be DE1 firmware.` };
		}
		let bytes: Uint8Array;
		try {
			bytes = await readAll(res, artifact.byteLength, onProgress);
		} catch (error) {
			return { kind: 'rejected', problem: error instanceof Error ? error.message : String(error) };
		}
		const verdict = verifyImageFor(artifact, bytes);
		if (verdict.ok) return { kind: 'ok', image: verdict.image, check: verdict.check };
		return { kind: 'rejected', problem: verdict.problem };
	}
	if (artifact.channel !== FirmwareChannel.NightlyDecenza) return { kind: 'blocked', detail };
	const what = gone
		? `${server} no longer has the file for build ${artifact.build}.`
		: `Couldn't download the firmware from ${server} (${detail}).`;
	return { kind: 'rejected', problem: `${what} Nothing was written to your DE1.` };
}

async function readAll(
	res: Response,
	expected: number,
	onProgress?: (received: number, total: number) => void
): Promise<Uint8Array> {
	const cap = expected * 2;
	if (res.body == null) {
		const all = new Uint8Array(await res.arrayBuffer());
		if (all.byteLength > cap) throw new Error('The download is far too large to be DE1 firmware.');
		return all;
	}
	const reader = res.body.getReader();
	const parts: Uint8Array[] = [];
	let received = 0;
	for (;;) {
		const { done, value } = await reader.read();
		if (done) break;
		parts.push(value);
		received += value.byteLength;
		// Audit L6: stop early instead of buffering an arbitrarily large body.
		if (received > cap) {
			await reader.cancel();
			throw new Error('The download is far too large to be DE1 firmware.');
		}
		onProgress?.(received, expected);
	}
	const out = new Uint8Array(received);
	let at = 0;
	for (const p of parts) {
		out.set(p, at);
		at += p.byteLength;
	}
	return out;
}
