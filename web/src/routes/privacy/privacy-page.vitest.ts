import { afterEach, describe, expect, it } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import PrivacyPage from './+page.svelte';

/**
 * Review 05 P2-2: the published privacy policy must name every third party
 * the app contacts. If a new service is added to the code, add it here and to
 * the page.
 */
describe('privacy policy page', () => {
	let component: ReturnType<typeof mount> | null = null;
	afterEach(() => {
		if (component) unmount(component);
		component = null;
		document.body.innerHTML = '';
	});

	function text(): string {
		const target = document.createElement('div');
		document.body.appendChild(target);
		component = mount(PrivacyPage, { target });
		flushSync();
		return target.textContent ?? '';
	}

	it.each([
		'decentespresso.com',
		'fonts.googleapis.com',
		'fonts.gstatic.com',
		't0.gstatic.com/faviconV2',
		'raw.githubusercontent.com',
		'fast.decentespresso.com',
		'api.github.com',
		'accounts.google.com',
		'ipinfo.io',
		'visualizer.coffee',
		'geocoding-api.open-meteo.com',
		'api.wikimedia.org',
		'Cloudflare'
	])('names %s', (host) => {
		expect(text()).toContain(host);
	});

	it('says what a site sees when a browser reads the screensaver’s feeds', () => {
		const t = text();
		expect(t).not.toMatch(/(Headlines|headlines|you add) \(Android\)/);
		expect(t).toMatch(/each of these sites also sees Crema's web address/);
	});

	it('says which names and measurements go to Visualizer (#767)', () => {
		const section = text().split('3.3 visualizer.coffee')[1].split('3.4 ')[0];
		expect(section).toMatch(/TDS\s+and extraction yield/);
		expect(section).toMatch(/who made it \(barista\)/);
		expect(section).toMatch(/from Android, the name you entered for who drank it/);
	});

	it('says the Decent upload is automatic once linked and what it contains', () => {
		const t = text();
		expect(t).toMatch(/Linking turns on\s+"upload each shot"/);
		expect(t).toMatch(/tasting notes/);
		expect(t).toMatch(/serial number/);
		expect(t).toMatch(/password is not stored/);
	});

	// Final review 05 N-2 / N-5: Android captures, Drive revoke, the full erase,
	// and every field the Decent record carries.
	it('describes the Android Bluetooth captures and their limits', () => {
		const t = text();
		expect(t).not.toMatch(/IndexedDB, web only/);
		expect(t).toMatch(/as many as you choose in Settings, Storage and backups/);
		expect(t).toMatch(/shots you pinned/);
		expect(t).not.toMatch(/14 days/);
	});

	it('says disconnecting Drive revokes access on Android too', () => {
		expect(text()).toMatch(/asks Google to revoke Crema's\s+access, on the web and on Android/);
	});

	it('lists what Android Erase all data removes', () => {
		const t = text();
		expect(t).toMatch(/your paired devices\s+and\s+Bluetooth captures/);
		expect(t).toMatch(/sync settings and activity logs/);
		expect(t).toMatch(/no backup copy left behind/);
	});

	it('says that firmware 1359 comes from GitHub', () => {
		const section = text().split('3.6 Firmware')[1].split('3.7 ')[0];
		expect(section).toMatch(/build 1359/);
		expect(section).toContain('raw.githubusercontent.com');
	});

	it('names the firmware version among the Decent upload fields', () => {
		expect(text()).toMatch(/serial number, model and firmware version/);
	});

	it('does not claim data never leaves the device', () => {
		expect(text()).not.toMatch(/This data never leaves your device/);
	});
});
