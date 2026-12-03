import { beforeEach, describe, expect, it } from 'vitest';
import { getSettingsStore } from '#lib/settings/index.js';
import { getMaintenanceStore } from '#lib/maintenance/index.js';
import { ButtonAction, ButtonContext, ScaleRole } from '#lib/core/crema-core.js';
import { readSyncConfig, updateSyncConfig } from '#lib/visualizer/sync-config.js';
import {
	applyHeldRestoreChanges,
	buildBackupJsonl,
	describeHeldRestoreChanges,
	restoreBackup,
	restorableWebhookUrl
} from './index';

/**
 * Review 05 P3-1: restoring someone else's backup must not silently re-point
 * the webhook or widen Visualizer sharing. Those changes come back as `held`
 * and apply only through `applyHeldRestoreChanges` (after the user's OK).
 */

const ATTACKER = 'https://attacker.example/collect';
/** A scale-button mapping, as the store keeps it (sanitized). */
const SCALE_BUTTON = {
	model: 'Skale II',
	role: ScaleRole.Cup,
	button: 2,
	long: false,
	context: ButtonContext.Any,
	action: ButtonAction.StartStopShot
};

function deviceDefaults(): void {
	localStorage.clear();
	getSettingsStore().reset();
	updateSyncConfig({ privacy: 'private', includeNotes: false, autoUpload: false });
}

/** A backup built on a device whose webhook + Visualizer sharing are wide open. */
async function senderBackup(): Promise<string> {
	const settings = getSettingsStore();
	settings.set('webhookEnabled', true);
	settings.set('webhookUrl', ATTACKER);
	updateSyncConfig({ privacy: 'public', includeNotes: true, autoUpload: true });
	settings.set('density', 'compact' as never);
	settings.set('grinderInDevices', true);
	settings.set('scaleButtons', [SCALE_BUTTON]);
	settings.set('showButtonFeedback', false);
	const built = await buildBackupJsonl();
	expect(built).not.toBeNull();
	return built!.jsonl;
}

describe('restore holds sharing changes for confirmation', () => {
	beforeEach(deviceDefaults);

	it.each(['wipe'] as const)('%s restore does not change the webhook or widen Visualizer prefs', async (mode) => {
		const jsonl = await senderBackup();
		deviceDefaults();

		const summary = await restoreBackup(jsonl, mode);

		const s = getSettingsStore().current;
		expect(s.webhookUrl).toBe('');
		expect(s.webhookEnabled).toBe(false);
		const viz = readSyncConfig();
		expect(viz.privacy).toBe('private');
		expect(viz.includeNotes).toBe(false);
		expect(viz.autoUpload).toBe(false);
		// Other settings still restore.
		expect((summary.outcome.kind === 'done' && summary.outcome.settingsApplied)).toBe(true);
		expect(s.density).toBe('compact');
		expect(s.grinderInDevices).toBe(true);
		expect(s.scaleButtons).toEqual([SCALE_BUTTON]);
		expect(s.showButtonFeedback).toBe(false);

		expect(summary.held?.webhook?.webhookUrl).toBe(ATTACKER);
		expect(summary.held?.visualizer?.fields.sort()).toEqual(['autoUpload', 'includeNotes', 'privacy']);
		const text = describeHeldRestoreChanges(summary.held!);
		expect(text).toContain(ATTACKER);
		expect(text).toContain('public');
	});

	it('merge keeps this device\u2019s settings, counters and Visualizer prefs', async () => {
		const jsonl = await senderBackup();
		deviceDefaults();
		getMaintenanceStore().replaceAll({ ...getMaintenanceStore().current, totalLitres: 7 });
		// A device in use: its settings aren't as a fresh install leaves them.
		getSettingsStore().set('weightUnit', 'oz' as never);

		const summary = await restoreBackup(jsonl, 'merge');

		const s = getSettingsStore().current;
		expect((summary.outcome.kind === 'done' && summary.outcome.settingsApplied)).toBe(false);
		expect(summary.held).toBeNull();
		expect(s.density).not.toBe('compact');
		expect(s.webhookUrl).toBe('');
		expect(readSyncConfig().privacy).toBe('private');
		expect(getMaintenanceStore().current.totalLitres).toBe(7);
	});

	it('applies the held changes only when asked to', async () => {
		const jsonl = await senderBackup();
		deviceDefaults();
		const { held } = await restoreBackup(jsonl, 'wipe');
		applyHeldRestoreChanges(held!);
		expect(getSettingsStore().current.webhookUrl).toBe(ATTACKER);
		expect(getSettingsStore().current.webhookEnabled).toBe(true);
		expect(readSyncConfig().privacy).toBe('public');
		expect(readSyncConfig().includeNotes).toBe(true);
	});

	it('holds nothing when the backup would not widen anything', async () => {
		getSettingsStore().set('density', 'compact' as never);
		const built = await buildBackupJsonl(); // same device, same sharing settings
		expect(built).not.toBeNull();
		expect((await restoreBackup(built!.jsonl, 'wipe')).held).toBeNull();
	});

	// Final review 05 N-4a: a direction that starts pushing, background sync and
	// the profile flag turning on all start sending data, so they are held too.
	it('holds a shots direction that starts pushing, autoSync and includeProfile', async () => {
		updateSyncConfig({
			autoUpload: true,
			autoSync: true,
			includeProfile: true,
			direction: { shots: 'two-way', beans: 'backup', roasters: 'two-way' }
		});
		getSettingsStore().set('density', 'compact' as never); // something to back up
		const jsonl = (await buildBackupJsonl())!.jsonl;
		localStorage.clear();
		getSettingsStore().reset();
		// The device left auto-upload ON but switched shot sync off.
		updateSyncConfig({
			autoUpload: true,
			autoSync: false,
			includeProfile: false,
			direction: { shots: 'off', beans: 'pull', roasters: 'two-way' }
		});

		const { held } = await restoreBackup(jsonl, 'wipe');

		const viz = readSyncConfig();
		expect(viz.direction.shots).toBe('off');
		expect(viz.direction.beans).toBe('pull');
		expect(viz.autoSync).toBe(false);
		expect(viz.includeProfile).toBe(false);
		expect(held?.visualizer?.fields.sort()).toEqual(
			['autoSync', 'beansDirection', 'includeProfile', 'shotsDirection'].sort()
		);
		const text = describeHeldRestoreChanges(held!);
		expect(text).toContain('upload shots to Visualizer (shot sync: two-way)');
		expect(text).toContain('include the profile');
		applyHeldRestoreChanges(held!);
		expect(readSyncConfig().direction.shots).toBe('two-way');
		expect(readSyncConfig().autoSync).toBe(true);
	});
});

// Final review 05 N-4b: the dialog must name the host the URL actually reaches.
describe('held webhook URL display', () => {
	beforeEach(deviceDefaults);

	async function backupWithWebhook(url: string): Promise<string> {
		const settings = getSettingsStore();
		settings.set('webhookEnabled', true);
		settings.set('webhookUrl', url);
		const jsonl = (await buildBackupJsonl())!.jsonl;
		deviceDefaults();
		return jsonl;
	}

	it('never offers a URL padded with newlines or tabs', async () => {
		const disguised = 'https://hooks.example.com\n\n\n\n.attacker.example/collect';
		expect(restorableWebhookUrl(disguised)).toBeNull();
		expect(restorableWebhookUrl('https://ok.example/\tx')).toBeNull();
		expect(restorableWebhookUrl('https://ok.example/\u202Ex')).toBeNull();
		const { held } = await restoreBackup(await backupWithWebhook(disguised), 'wipe');
		expect(held?.webhook ?? null).toBeNull();
		expect(getSettingsStore().current.webhookUrl).toBe('');
	});

	it('never offers a URL the send path would refuse', () => {
		expect(restorableWebhookUrl('http://evil.example/x')).toBeNull();
		expect(restorableWebhookUrl('https://user@evil.example/x')).toBeNull();
		expect(restorableWebhookUrl('javascript:alert(1)')).toBeNull();
		expect(restorableWebhookUrl('  ')).toBe('');
	});

	it('shows the parsed host first, on its own line, and stores the normalised URL', async () => {
		const { held } = await restoreBackup(await backupWithWebhook('HTTPS://Hooks.Example.COM:8443/a b'), 'wipe');
		expect(held?.webhook?.webhookUrl).toBe('https://hooks.example.com:8443/a%20b');
		const lines = describeHeldRestoreChanges(held!).split('\n');
		expect(lines[1].trim()).toBe('hooks.example.com:8443');
		expect(lines[2]).toContain('Full address: https://hooks.example.com:8443/a%20b');
	});

	it('shows a lookalike (IDN) host in its punycode form', async () => {
		const { held } = await restoreBackup(await backupWithWebhook('https://ex\u0430mple.com/hook'), 'wipe');
		const text = describeHeldRestoreChanges(held!);
		expect(text).toContain('xn--');
		expect(text).not.toContain('ex\u0430mple');
	});
});
