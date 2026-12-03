// Unit check for scripts/settings-write-guard.mjs (#610), on a sample tree:
// `node --test scripts/settings-write-guard.test.mjs`.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { check, counts, scan, settingFields } from './settings-write-guard.mjs';

function tree(files) {
	const root = mkdtempSync(join(tmpdir(), 'settings-write-guard-'));
	for (const [path, text] of Object.entries(files)) {
		mkdirSync(dirname(join(root, path)), { recursive: true });
		writeFileSync(join(root, path), text);
	}
	return root;
}

const PREFS = 'android/app/src/main/java/coffee/crema/settings/AppPrefs.kt';
const UI = 'android/app/src/main/java/coffee/crema/ui';
const base = {
	[PREFS]:
		'data class AppPrefs(\n    val stopOnWeight: Boolean = true,\n    val autoTare: Boolean = true,\n    val activeProfileId: String? = null,\n    val qcGrind: String? = null,\n)\n',
	'web/src/lib/components/brew/Dash.svelte':
		"settings.set('stopOnWeight', v);\n// settings.set('x') in a comment\n * settings.set( in a doc line\n",
	'web/src/lib/components/brew/Dash.vitest.ts': "settings.set('stopOnWeight', v);\n",
	// Not a guarded folder.
	'web/src/lib/components/settings/Page.svelte': "settings.set('stopOnWeight', v);\n",
	[`${UI}/screens/BrewScreen.kt`]: 'onStopOnWeight = vm::setStopOnWeight,\n',
	[`${UI}/MainViewModel.kt`]:
		'fun setStopOnWeight(on: Boolean) = machine.execute(MachineCommand.SetStopOnWeight(on))\nsetActiveProfile(id)\nsetQcGrind("2")\n',
	// Where settings writes belong.
	[`${UI}/screens/SettingsScreen.kt`]: 'CremaSwitch(ui.autoTare, vm::setAutoTare)\n',
	[`${UI}/SettingsController.kt`]: 'setAutoTare(true)\n'
};

test('reads the setting fields, leaving out the selection and the grind', () => {
	assert.deepEqual(settingFields(base[PREFS]), ['stopOnWeight', 'autoTare']);
});

test('counts writes in the guarded folders and AppPrefs setter calls outside Settings', () => {
	const root = tree(base);
	try {
		const writes = scan(root);
		assert.deepEqual(counts(writes), {
			[`${UI}/screens/BrewScreen.kt`]: 1,
			'web/src/lib/components/brew/Dash.svelte': 1
		});
		assert.deepEqual(check(writes, counts(writes)), []);
	} finally {
		rmSync(root, { recursive: true });
	}
});

test('a new write fails and names the line; a removed one asks to lower the list', () => {
	const root = tree({
		...base,
		'web/src/lib/components/history/Detail.svelte': "settings.set('autoTareOnShotStart', shot.autoTare);\n",
		[`${UI}/MainViewModel.kt`]: base[`${UI}/MainViewModel.kt`] + 'setAutoTare(shot.autoTare)\n'
	});
	try {
		const writes = scan(root);
		const allow = {
			[`${UI}/screens/BrewScreen.kt`]: 1,
			'web/src/lib/components/brew/Dash.svelte': 2
		};
		const failures = check(writes, allow).join('\n');
		assert.match(failures, /Detail\.svelte: 1 global settings writes, 0 allowed/);
		assert.match(failures, /Detail\.svelte:1: settings\.set\('autoTareOnShotStart'/);
		assert.match(failures, /MainViewModel\.kt: 1 global settings writes, 0 allowed/);
		assert.match(failures, /Dash\.svelte: 1 global settings writes, 2 allowed\. Lower the list/);
	} finally {
		rmSync(root, { recursive: true });
	}
});
