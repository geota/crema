// Compare hosted assets to the exact build being deployed. No browser data or
// credentials are accessed; redirects are rejected so a stale host can't pass.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFile, readdir } from 'node:fs/promises';
import { join } from 'node:path';

const [host, build] = process.argv.slice(2);
if (!host || !build) throw new Error('Usage: node deploy/verify.mjs https://host web/build');
const origin = new URL(host);
assert.equal(origin.protocol, 'https:');
assert.equal(origin.href, `${origin.origin}/`, 'provide an origin, not a path');
const digest = (bytes) => createHash('sha256').update(bytes).digest('hex');

async function check(path, file, mime, navigate = false) {
	const response = await fetch(new URL(path, origin), {
		redirect: 'error',
		headers: navigate ? { accept: 'text/html', 'sec-fetch-mode': 'navigate' } : {},
		signal: AbortSignal.timeout(30_000)
	});
	assert.equal(response.status, 200, path);
	assert.match(response.headers.get('content-type') ?? '', mime, path);
	assert.equal(response.headers.get('content-security-policy'), "frame-ancestors 'none'", path);
	assert.equal(response.headers.get('x-frame-options'), 'DENY', path);
	assert.equal(response.headers.get('x-content-type-options'), 'nosniff', path);
	assert.equal(response.headers.get('referrer-policy'), 'strict-origin-when-cross-origin', path);
	assert.equal(response.headers.get('permissions-policy'), 'bluetooth=(self), camera=(), microphone=()', path);
	if (path.startsWith('/_app/immutable/')) {
		assert.match(response.headers.get('cache-control') ?? '', /\bmax-age=31536000\b/, path);
		assert.match(response.headers.get('cache-control') ?? '', /\bimmutable\b/, path);
	}
	assert.equal(digest(Buffer.from(await response.arrayBuffer())), digest(await readFile(join(build, file))), path);
	console.log(`OK ${path}`);
}

await check('/', 'index.html', /^text\/html\b/, true);
await check('/history', 'index.html', /^text\/html\b/, true);
await check('/manifest.webmanifest', 'manifest.webmanifest', /^application\/(?:manifest\+)?json\b/);
await check('/sw.js', 'sw.js', /^(?:application|text)\/(?:javascript|ecmascript)\b/);
const paths = (await readdir(join(build, '_app', 'immutable'), { recursive: true }))
	.map((file) => file.replaceAll('\\', '/'));
const js = paths.find((file) => file.endsWith('.js'));
const wasm = paths.filter((file) => file.endsWith('.wasm'));
assert.ok(js, 'no JS in build');
assert.ok(wasm.length >= 2, 'missing core/history WASM');
await check(`/_app/immutable/${js}`, `_app/immutable/${js}`, /^(?:application|text)\/(?:javascript|ecmascript)\b/);
for (const file of wasm) await check(`/_app/immutable/${file}`, `_app/immutable/${file}`, /^application\/wasm\b/);
