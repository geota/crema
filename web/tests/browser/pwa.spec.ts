/**
 * The production service worker (geota/crema#172): the app shell starts
 * offline, the wasm cores are precached, and a new deploy is offered, never
 * applied behind the user's back.
 *
 * Runs against `build/` from `pnpm build` (not the W0 harness), served here by
 * a small static server with adapter-static's SPA fallback, the way
 * Cloudflare Workers Static Assets serves it. `pnpm test:pwa`; its own Playwright config
 * (`playwright.pwa.config.ts`), so `pnpm test:browser` doesn't need a build.
 *
 * Each test copies `build/` to a temp dir and serves the copy, so a "new
 * deploy" can be made by editing the copy's `sw.js` the way a rebuild does.
 */
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import type { AddressInfo } from 'node:net';
import { expect, test, type Page } from '@playwright/test';

const web = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const build = path.join(web, 'build');

const MIME: Record<string, string> = {
	'.html': 'text/html; charset=utf-8',
	'.js': 'text/javascript; charset=utf-8',
	'.css': 'text/css; charset=utf-8',
	'.json': 'application/json',
	'.webmanifest': 'application/manifest+json',
	'.wasm': 'application/wasm',
	'.png': 'image/png',
	'.svg': 'image/svg+xml',
	'.ico': 'image/x-icon',
	'.woff2': 'font/woff2'
};

type Site = { url: string; root: string; close: () => Promise<void> };

/** Serve a copy of `build/`: files as they are, any other path the fallback page. */
/** A copy of the build on a server of its own; its service worker takes `workerMs` to answer. */
async function serveCopy(workerMs = 0): Promise<Site> {
	const root = fs.mkdtempSync(path.join(os.tmpdir(), 'crema-pwa-'));
	fs.cpSync(build, root, { recursive: true });
	let closed = false;
	const server = http.createServer((req, res) => {
		if (closed) return void res.destroy();
		const pathname = decodeURIComponent(new URL(req.url ?? '/', 'http://x').pathname);
		let file = path.join(root, path.normalize(pathname));
		if (!file.startsWith(root) || !fs.existsSync(file) || fs.statSync(file).isDirectory()) {
			file = path.join(root, 'index.html');
		}
		// Every update check reaches the server, as it does on Pages for sw.js.
		res.writeHead(200, {
			'content-type': MIME[path.extname(file)] ?? 'application/octet-stream',
			'cache-control': 'no-cache'
		});
		// Read now: a test may remove the file, or the site, before it is sent.
		const body = fs.readFileSync(file);
		const send = () => res.end(body);
		if (workerMs && pathname === '/sw.js') setTimeout(send, workerMs);
		else send();
	});
	await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
	const { port } = server.address() as AddressInfo;
	return {
		url: `http://127.0.0.1:${port}`,
		root,
		close: () =>
			new Promise<void>((resolve) => {
				// A request still open ends here, and the files go last: neither may fail the next test.
				closed = true;
				server.close(() => {
					fs.rmSync(root, { recursive: true, force: true });
					resolve();
				});
				server.closeAllConnections();
			})
	};
}

/** The wasm files the build ships (the de1 core, and the history store's once W1 lands). */
function builtWasm(): string[] {
	return fs
		.readdirSync(path.join(build, '_app/immutable'), { recursive: true, encoding: 'utf8' })
		.filter((f) => f.endsWith('.wasm'))
		.map((f) => `_app/immutable/${f.split(path.sep).join('/')}`)
		.sort();
}

/** The app shell rendered (the core loaded), not the core-failed page. */
async function expectShell(page: Page): Promise<void> {
	await expect(page.locator('main.shell-content')).toBeVisible({ timeout: 30_000 });
	await expect(page.getByText('Failed to load the core')).toHaveCount(0);
}

/** Wait until a service worker controls the page. */
async function waitForController(page: Page): Promise<void> {
	await page.waitForFunction(() => navigator.serviceWorker.controller !== null, null, { timeout: 30_000 });
}

test.beforeAll(() => {
	if (!fs.existsSync(path.join(build, 'sw.js'))) {
		throw new Error(`${build}/sw.js is missing: run \`pnpm build\` before \`pnpm test:pwa\``);
	}
});

test('the shell starts offline from the precache, wasm included', async ({ context, page }) => {
	const site = await serveCopy();
	try {
		await page.goto(site.url);
		await expectShell(page);
		await waitForController(page);

		// Every wasm the build ships is in the precache (none refused for size).
		const wasm = builtWasm();
		expect(wasm.length).toBeGreaterThan(0);
		const cached = await page.evaluate(async () => {
			const names = (await caches.keys()).filter((n) => n.includes('precache'));
			const urls: string[] = [];
			for (const n of names) {
				for (const r of await (await caches.open(n)).keys()) urls.push(new URL(r.url).pathname.slice(1));
			}
			return urls;
		});
		for (const w of wasm) expect(cached).toContain(w);

		await context.setOffline(true);
		await page.reload();
		await expectShell(page);
		// A deep link opens offline too: the worker answers navigations with the shell.
		await page.goto(`${site.url}/history`);
		await expectShell(page);
	} finally {
		await context.setOffline(false);
		await site.close();
	}
});

test('Google Fonts are runtime-cached and served offline', async ({ context, page }) => {
	// Stand-ins for Google's servers, so the test needs no internet. In
	// Chromium, context routes also see the worker's own fetches.
	const css = 'https://fonts.googleapis.com/css2?family=Newsreader';
	const font = 'https://fonts.gstatic.com/s/crema-test/v1/test.woff2';
	await context.route('https://fonts.googleapis.com/**', (r) =>
		r.fulfill({ status: 200, contentType: 'text/css', body: '/* stand-in */' })
	);
	await context.route('https://fonts.gstatic.com/**', (r) =>
		r.fulfill({ status: 200, contentType: 'font/woff2', body: Buffer.from('wOF2') })
	);
	const site = await serveCopy();
	try {
		await page.goto(site.url);
		await expectShell(page);
		await waitForController(page);

		// Through the worker now: the stylesheet (StaleWhileRevalidate) and a
		// font file (CacheFirst, opaque responses cacheable).
		const fetchAll = (urls: string[]) =>
			page.evaluate(
				(us) =>
					Promise.all(
						us.map((u) =>
							fetch(u, { mode: 'no-cors' }).then(
								() => 'ok',
								() => 'failed'
							)
						)
					),
				urls
			);
		expect(await fetchAll([css, font])).toEqual(['ok', 'ok']);
		await expect
			.poll(() =>
				page.evaluate(async () => {
					const urls = async (name: string) =>
						(await caches.has(name)) ? (await (await caches.open(name)).keys()).map((r) => r.url) : [];
					return {
						stylesheets: await urls('google-fonts-stylesheets'),
						webfonts: await urls('google-fonts-webfonts')
					};
				})
			)
			// The app's own stylesheet is there too: the first visit's reload put the worker in charge.
			.toEqual({ stylesheets: expect.arrayContaining([css]), webfonts: [font] });

		await context.unrouteAll();
		await context.setOffline(true);
		// Cached: served offline. Not cached: fails (the network is really gone).
		expect(await fetchAll([css, font, font.replace('test.woff2', 'other.woff2')])).toEqual([
			'ok',
			'ok',
			'failed'
		]);
	} finally {
		await context.setOffline(false);
		await site.close();
	}
});

test('a new deploy is offered, waits for the user, and applies on Reload', async ({ page }) => {
	const site = await serveCopy();
	try {
		await page.goto(site.url);
		await expectShell(page);
		await waitForController(page);
		// Marks this page load: a reload clears it.
		await page.evaluate(() => {
			(window as unknown as { __loaded: number }).__loaded = 1;
		});

		// A new deploy: a rebuild changes the fallback page's revision in sw.js.
		const swPath = path.join(site.root, 'sw.js');
		const sw = fs.readFileSync(swPath, 'utf8');
		const next = sw.replace(/(url:\s*["'`]index\.html["'`],\s*revision:\s*["'`])[0-9a-f]+/, '$1' + 'f'.repeat(32));
		expect(next).not.toBe(sw);
		fs.writeFileSync(swPath, next);
		await page.evaluate(async () => {
			await (await navigator.serviceWorker.getRegistration())?.update();
		});

		const offer = page.getByText('Crema has been updated. Reload when you are ready.');
		await expect(offer).toBeVisible({ timeout: 30_000 });
		// The new worker waits (no skipWaiting) and the page is not reloaded.
		await page.waitForTimeout(3_000);
		expect(
			await page.evaluate(async () => ({
				loaded: (window as unknown as { __loaded?: number }).__loaded,
				waiting: (await navigator.serviceWorker.getRegistration())?.waiting?.state ?? null
			}))
		).toEqual({ loaded: 1, waiting: 'installed' });
		await expect(offer).toBeVisible();

		// Reload hands over to the new worker and reloads once.
		await Promise.all([
			page.waitForEvent('load'),
			page.getByRole('button', { name: 'Reload' }).click()
		]);
		await expectShell(page);
		const state = () =>
			page.evaluate(async () => {
				const reg = await navigator.serviceWorker.getRegistration();
				return {
					loaded: (window as unknown as { __loaded?: number }).__loaded ?? null,
					waiting: reg?.waiting ?? null,
					active: reg?.active?.state ?? null
				};
			});
		// WebKit leaves a page that loaded mid-activation reading `activating`
		// (the same on the 1.x plugin's worker), so `activated` is checked on
		// the next load below.
		expect((await state()).waiting).toBeNull();
		expect((await state()).loaded).toBeNull();
		await expect(offer).toHaveCount(0);

		// Applied, not offered again: the next launch runs the new build quietly.
		await page.reload();
		await expectShell(page);
		await expect.poll(state).toEqual({ loaded: null, waiting: null, active: 'activated' });
		await page.waitForTimeout(1_000);
		await expect(offer).toHaveCount(0);
	} finally {
		await site.close();
	}
});

const ELSEWHERE = 'Crema is open in another tab';

test('one tab runs Crema: a second one is refused until the first is closed (#1334)', async ({ context, page }) => {
	const site = await serveCopy();
	try {
		await page.goto(site.url);
		await expectShell(page);
		const second = await context.newPage();
		await second.goto(site.url);
		const refused = second.getByRole('heading', { name: ELSEWHERE });
		await expect(refused).toBeVisible({ timeout: 15_000 });
		await second.getByRole('button', { name: 'Try again' }).click();
		await second.waitForLoadState();
		await expect(refused).toBeVisible({ timeout: 15_000 });
		await expectShell(page);
		// Settings opens these in a tab of their own.
		await second.goto(`${site.url}/privacy`);
		await expect(second.getByRole('heading', { name: 'Privacy Policy' }).first()).toBeVisible({ timeout: 15_000 });
		await second.getByRole('link', { name: 'Back to Crema' }).click();
		await expect(refused).toBeVisible({ timeout: 15_000 });
		await page.close();
		await second.getByRole('button', { name: 'Try again' }).click();
		await expectShell(second);
	} finally {
		await site.close();
	}
});

test('a tab of a build from before the one-tab lock keeps a new one out until it is closed (#1334)', async ({ context, page }) => {
	const site = await serveCopy();
	try {
		// What such a build holds while it is open.
		fs.writeFileSync(path.join(site.root, 'older.html'), `<title>older</title><script>
			navigator.locks.request('crema-history-tab:older', () => { document.title = 'held'; return new Promise(() => {}); });
		</script>`);
		await page.goto(`${site.url}/older.html`);
		await expect(page).toHaveTitle('held');
		const second = await context.newPage();
		await second.goto(site.url);
		await expect(second.getByRole('heading', { name: ELSEWHERE })).toBeVisible({ timeout: 15_000 });
		// The older tab, reloaded into this build, is not kept out by the one it refused.
		await page.goto(site.url);
		await expectShell(page);
		await page.close();
		await second.getByRole('button', { name: 'Try again' }).click();
		await expectShell(second);
	} finally {
		await site.close();
	}
});

test('a reload, and coming back from another site, start Crema again (#1334)', async ({ page }) => {
	const site = await serveCopy();
	const other = await serveCopy();
	try {
		await page.goto(site.url);
		await expectShell(page);
		for (let i = 0; i < 3; i++) {
			await page.reload();
			await expectShell(page);
		}
		// A sign-in goes to another site and comes back as a new page, while the
		// browser may keep the old one for its Back button.
		await page.goto(`${other.url}/sw-window-count.js`);
		await page.goto(`${site.url}/history`);
		await expectShell(page);
		await page.goto(`${other.url}/sw-window-count.js`);
		await page.goBack();
		await expectShell(page);
	} finally {
		await site.close();
		await other.close();
	}
});

test('the service worker counts the open windows for the history flip (#310 M2)', async ({ context, page }) => {
	const site = await serveCopy();
	const count = (p: Page) =>
		p.evaluate(
			() =>
				new Promise<number | null>((resolve) => {
					void navigator.serviceWorker.getRegistration().then((reg) => {
						const sw = reg?.active;
						if (!sw) return resolve(null);
						const ch = new MessageChannel();
						ch.port1.onmessage = (e) => resolve((e.data as { count: number | null }).count);
						sw.postMessage({ type: 'CREMA_WINDOW_COUNT' }, [ch.port2]);
					});
				})
		);
	try {
		await page.goto(site.url);
		await expectShell(page);
		await waitForController(page);
		expect(await count(page)).toBe(1);
		const second = await context.newPage();
		await second.goto(site.url);
		// One tab runs Crema (#1334); the other still counts as a window.
		await expect(second.getByRole('heading', { name: ELSEWHERE })).toBeVisible({ timeout: 15_000 });
		expect(await count(page)).toBe(2);
		await second.close();
		// clients.matchAll() may still list a just-closed window for a moment (WebKit). A
		// stale count only ever refuses a flip (it retries at the next boot), so wait for
		// it to settle rather than read it once.
		await expect.poll(() => count(page), { timeout: 10_000 }).toBe(1);
	} finally {
		await site.close();
	}
});

/**
 * Whether each load of Crema said that recipes can't run, told by the page
 * itself. Asking a page anything through Playwright counts as someone using it
 * (`navigator.userActivation`), and then Crema doesn't reload by itself. A
 * trace asks too: such a test is `@untouched`, in a project without one.
 */
async function watchLoads(page: Page): Promise<{ off: boolean; used: boolean }[]> {
	const seen: { off: boolean; used: boolean }[] = [];
	page.on('console', (m) => {
		const [tag, load, what] = m.text().split(' ');
		if (tag !== 'watch') return;
		if (what === 'shown') seen[Number(load)] = { off: false, used: m.text().endsWith('used') };
		else if (seen[Number(load)]) seen[Number(load)].off = true;
	});
	await page.addInitScript(() => {
		const n = Number(sessionStorage.getItem('watch') ?? 0);
		sessionStorage.setItem('watch', String(n + 1));
		let shown = false;
		const t = setInterval(() => {
			if (!shown && document.querySelector('main.shell-content')) {
				shown = true;
				console.log(`watch ${n} shown ${navigator.userActivation.hasBeenActive ? 'used' : 'fresh'}`);
			}
			if (shown && document.querySelector('[data-testid="recipes-need-history"]')) {
				console.log(`watch ${n} off`);
				clearInterval(t);
			}
		}, 50);
	});
	return seen;
}

/** A page of the site that isn't Crema: it only touches the private files. */
const outside = (site: Site) => `${site.url}/${fs.readdirSync(site.root).find((f) => f.endsWith('.png'))}`;

/** Crema on its history database, closed: the second start moves to it. */
async function onHistoryDb(page: Page, site: Site): Promise<void> {
	test.skip(test.info().project.name !== 'chromium', 'the history database on OPFS, in Chrome');
	await page.goto(site.url);
	await expectShell(page);
	await waitForController(page);
	await expect
		.poll(
			async () => {
				await page.reload();
				await expectShell(page);
				return page.evaluate(() => localStorage.getItem('crema.history.sqlite') ?? '');
			},
			{ timeout: 40_000, intervals: [2_000] }
		)
		.toContain('"done"');
	await expect(page.locator('main.shell-content')).toBeVisible();
}

test('a history file that is held: Crema starts without recipes, and the history opens by itself once it is free (#1343)', async ({ context, page }) => {
	const site = await serveCopy();
	try {
		await onHistoryDb(page, site);
		await page.goto(`${site.url}/profiles`);
		await expect(page.locator('#recipes')).toBeVisible();
		await expect(page.getByTestId('recipes-need-history'), 'recipes run').toHaveCount(0);

		await page.goto(outside(site));
		const holder = await context.newPage();
		await holder.goto(outside(site));
		const held = await holder.evaluate(async () => {
			const code = `const all = [];
				const take = async (dir) => { for await (const h of dir.values()) {
					if (h.kind === 'directory') await take(h);
					else all.push(await h.createSyncAccessHandle());
				} };
				onmessage = async () => {
					for (let i = 0; ; i++) {
						try { await take(await (await navigator.storage.getDirectory()).getDirectoryHandle('.crema-history-db')); break; }
						catch (e) { for (const h of all.splice(0)) h.close(); if (i > 50) throw e; await new Promise((r) => setTimeout(r, 200)); }
					}
					postMessage(all.length);
				};`;
			const worker = new Worker(URL.createObjectURL(new Blob([code], { type: 'text/javascript' })));
			(window as unknown as { holder: Worker }).holder = worker;
			return new Promise<number>((resolve, reject) => {
				worker.onmessage = (e) => resolve(e.data as number);
				worker.onerror = (e) => reject(new Error(e.message));
				worker.postMessage(null);
			});
		});
		expect(held).toBeGreaterThan(0);

		await page.goto(`${site.url}/profiles`);
		await expectShell(page);
		await expect(page.getByTestId('recipes-need-history')).toHaveText('Recipes can’t run until your shot history opens.');
		await expect(page.getByText('can’t be opened right now')).toBeVisible({ timeout: 40_000 });
		await holder.evaluate(() => (window as unknown as { holder: Worker }).holder.terminate());
		// Someone has used this page (this test did): the reload is theirs.
		const ready = page.getByTestId('recipes-ready');
		await expect(ready).toBeVisible({ timeout: 90_000 });
		const loaded = page.waitForEvent('load', { timeout: 30_000 });
		await ready.getByRole('button', { name: 'Reload' }).click();
		await loaded;
		await expectShell(page);
		await expect(page.getByText('can’t be opened right now')).toHaveCount(0);
		await expect(page.getByTestId('recipes-need-history'), 'recipes run again').toHaveCount(0);
	} finally {
		await site.close();
	}
});

test('a first visit: Crema sets itself up, reloads once, and has recipes (#1343)', async ({ page }) => {
	const site = await serveCopy();
	try {
		let loads = 0;
		page.on('load', () => { loads++; });
		await page.goto(`${site.url}/profiles`);
		if (test.info().project.name === 'chromium') {
			await expect(page.getByText('Setting up Crema…')).toBeVisible();
			await expect(page.locator('main.shell-content'), 'the app doesn’t show yet').toHaveCount(0);
		}
		await expectShell(page);
		if (test.info().project.name === 'chromium') {
			await expect(page.locator('#recipes')).toBeVisible();
			await expect(page.getByTestId('recipes-need-history'), 'recipes run').toHaveCount(0);
			await expect.poll(() => page.evaluate(() => localStorage.getItem('crema.history.sqlite')), { timeout: 15_000 }).toContain('"done"');
			expect(loads).toBe(2);
		}
		await page.waitForTimeout(4_000);
		expect(loads, 'no loop').toBeLessThanOrEqual(2);
	} finally {
		await site.close();
	}
});

test('a first visit on a slow connection: Crema starts without recipes, then reloads once for them (#1343) @untouched', async ({ page, browserName }) => {
	test.skip(browserName !== 'chromium', 'recipes run in Chromium here');
	test.setTimeout(90_000);
	const site = await serveCopy(14_000);
	try {
		const seen = await watchLoads(page);
		await page.goto(`${site.url}/profiles`);
		await expect.poll(() => seen, { timeout: 60_000 }).toHaveLength(2);
		expect(seen[0], 'it started without recipes, and nobody used it').toEqual({ off: true, used: false });
		await expect(page.locator('#recipes')).toBeVisible({ timeout: 30_000 });
		await expect(page.getByTestId('recipes-need-history')).toHaveCount(0);
		await page.waitForTimeout(3_000);
		expect(seen, 'once').toHaveLength(2);
	} finally {
		await site.close();
	}
});

test('a first visit whose service worker can’t be stored: Crema starts without recipes (#1343)', async ({ page }) => {
	const site = await serveCopy();
	try {
		fs.rmSync(path.join(site.root, 'sw.js'));
		let loads = 0;
		page.on('load', () => { loads++; });
		await page.goto(`${site.url}/profiles`);
		await expectShell(page);
		await expect(page.getByTestId('recipes-need-history')).toBeVisible();
		expect(loads).toBe(1);
	} finally {
		await site.close();
	}
});

test('a damaged history pool: Crema starts, and says why recipes can’t run (#1343)', async ({ page }) => {
	const site = await serveCopy();
	try {
		await onHistoryDb(page, site);
		await page.goto(outside(site));
		await page.evaluate(async () => {
			// A slot whose name isn't NUL-terminated: the pool refuses to open.
			const code = `onmessage = async () => {
				const pool = await (await navigator.storage.getDirectory()).getDirectoryHandle('.crema-history-db');
				const slots = await pool.getDirectoryHandle('.opaque');
				const h = await (await slots.getFileHandle('PLANTEDBADSLOT', { create: true })).createSyncAccessHandle();
				h.write(new Uint8Array(8192).fill(0x41), { at: 0 }); h.flush(); h.close();
				postMessage('planted');
			};`;
			const worker = new Worker(URL.createObjectURL(new Blob([code], { type: 'text/javascript' })));
			await new Promise((resolve, reject) => {
				worker.onmessage = resolve;
				worker.onerror = (e) => reject(new Error(e.message));
				worker.postMessage(null);
			});
		});
		await page.goto(`${site.url}/profiles`);
		await expectShell(page);
		await expect(page.getByTestId('recipes-need-history')).toHaveText('Recipes can’t run until your shot history opens.');
		await expect(page.getByText('can’t be opened right now')).toBeVisible({ timeout: 30_000 });
	} finally {
		await site.close();
	}
});
