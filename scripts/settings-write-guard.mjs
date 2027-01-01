#!/usr/bin/env node
// #610 / #607: a guard against global settings writes from screens that
// aren't Settings. "Start from this shot" on web flipped Settings ›
// stop-on-weight and auto-tare for every later shot; a next-shot change
// belongs in the next-shot overrides, and a global setting is written from
// Settings (or a Quick Controls toggle that is the setting).
//
//   web      `settings.set(` in web/src/lib/components/{brew,history,beans,
//            profiles} and web/src/routes/{history,beans,profiles}.
//   android  calls of an AppPrefs setter (`set<Field>(`, a `::set<Field>`
//            reference, or `MachineCommand.Set<Field>(`, for every AppPrefs field that is a
//            setting, not a selection, a device binding or bookkeeping)
//            anywhere in android/app/src/main outside ui/screens/Settings*,
//            ui/phone/PhoneSettings* and the settings controllers. A setter's
//            own declaration (`fun set<Field>(`) is not a call.
//
// Comment lines and tests are not counted. The writes there today are listed
// per file in settings-write-guard.allow.json (the Quick Controls toggles,
// which are the global settings). A file over its count fails and prints the
// lines: route the change through the next-shot overrides, or move it to
// Settings. A file under its count fails too, until the list is lowered in
// the same change (`--write`), so it only goes down except for explicitly
// approved global-setting controls. #823: the notification's Turn off
// schedule action intentionally disables the persisted master setting;
// MainViewModel's third accounted write is that control, not a shot override.
// The Steps entry in the web History graph's legend is the same kind: it is the
// remembered chart line itself (shot-insight spec, part A), so ShotDetail has one.
// "Behind the graph" (shot-insight spec, part B) has two outside Settings: the
// choice opened from the label on Brew's graph is the setting itself (web
// BehindLabel, Android BehindGraph), and "Use this" on a saved shot turns Shot to
// match on (web lib/history/match.ts, not scanned; Android MainViewModel's fourth).
//
//   node scripts/settings-write-guard.mjs            check against the list
//   node scripts/settings-write-guard.mjs --write    write the current counts
//   --root DIR --allow FILE                          another tree (the unit test)
//
// Node built-ins only; runs from anywhere (CI web job, pre-push hook).
import { readdirSync, readFileSync, writeFileSync, existsSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const WEB_DIRS = [
	'web/src/lib/components/brew',
	'web/src/lib/components/history',
	'web/src/lib/components/beans',
	'web/src/lib/components/profiles',
	'web/src/routes/history',
	'web/src/routes/beans',
	'web/src/routes/profiles'
];
const WEB_EXT = ['.svelte', '.ts', '.js'];
const WEB_WRITE = /\bsettings\.set\(/;

const ANDROID_DIR = 'android/app/src/main/java';
const APP_PREFS = 'android/app/src/main/java/coffee/crema/settings/AppPrefs.kt';
/** Where a settings write belongs (relative to the app package dir). */
const ANDROID_ALLOWED = [
	/\/coffee\/crema\/ui\/screens\/Settings[^/]*\.kt$/,
	/\/coffee\/crema\/ui\/phone\/PhoneSettings[^/]*\.kt$/,
	/\/coffee\/crema\/ui\/SettingsController\.kt$/,
	/\/coffee\/crema\/ui\/MachineConfigController\.kt$/,
	/\/coffee\/crema\/ui\/RemoteConfigController\.kt$/,
	/\/coffee\/crema\/settings\//
];
/**
 * AppPrefs fields that aren't global settings: Brew's selection and grind
 * (what "Start from this shot" sets), device bindings, and bookkeeping.
 */
const NOT_SETTINGS = new Set([
	'activeProfileId',
	'profileCleared',
	'activeRecipeId',
	'qcGrind',
	'de1Address',
	'scaleAddress',
	'scaleName',
	'grinderAddress',
	'grinderName',
	'grinderLinkedAddress',
	'grinderLinkedId',
	'proxyRole',
	'proxyPrimaryHost',
	'proxyPrimaryPort',
	'replayPrimary',
	'de1CompanionId',
	'scaleCompanionId',
	'companionDeclined',
	'lastUpdateCheckAtMs',
	'lastSeenLatestVersion',
	'lastBrewLogMethod'
]);

const TEST_FILE = /\.(vitest|test|spec)\.(ts|js)$/;
const COMMENT = /^\s*(\/\/|\*|\/\*)/;

function walk(root, dir, out) {
	let entries;
	try {
		entries = readdirSync(join(root, dir), { withFileTypes: true });
	} catch {
		return out;
	}
	for (const e of entries) {
		const rel = `${dir}/${e.name}`;
		if (e.name === 'node_modules' || e.name.startsWith('.')) continue;
		if (e.isDirectory()) walk(root, rel, out);
		else if (e.isFile()) out.push(rel);
	}
	return out;
}

/** The AppPrefs fields that are settings, from the data class in `text`. */
export function settingFields(text) {
	const start = text.indexOf('data class AppPrefs(');
	if (start < 0) return [];
	const end = text.indexOf('\n)', start);
	const body = text.slice(start, end < 0 ? undefined : end);
	const fields = [...body.matchAll(/^\s+(?:override\s+)?val\s+([a-z][A-Za-z0-9]*)\s*:/gm)].map((m) => m[1]);
	return fields.filter((f) => !NOT_SETTINGS.has(f));
}

/** Every counted write in the tree at `root`, per file: `file:line: text`. */
export function scan(root) {
	const writes = {};
	const add = (file, i, line) => (writes[file] ??= []).push(`${file}:${i + 1}: ${line.trim()}`);

	for (const dir of WEB_DIRS) {
		for (const file of walk(root, dir, []).sort()) {
			if (!WEB_EXT.some((x) => file.endsWith(x)) || TEST_FILE.test(file)) continue;
			readFileSync(join(root, file), 'utf8')
				.split('\n')
				.forEach((line, i) => {
					if (!COMMENT.test(line) && WEB_WRITE.test(line)) add(file, i, line);
				});
		}
	}

	const prefsPath = join(root, APP_PREFS);
	const fields = existsSync(prefsPath) ? settingFields(readFileSync(prefsPath, 'utf8')) : [];
	if (fields.length > 0) {
		const names = fields.map((f) => f[0].toUpperCase() + f.slice(1)).join('|');
		const call = new RegExp(`(?:\\bset|\\bMachineCommand\\.Set)(?:${names})\\(|::set(?:${names})\\b`);
		const decl = new RegExp(`\\bfun\\s+set(?:${names})\\(`);
		for (const file of walk(root, ANDROID_DIR, []).sort()) {
			if (!file.endsWith('.kt') || ANDROID_ALLOWED.some((re) => re.test(file))) continue;
			readFileSync(join(root, file), 'utf8')
				.split('\n')
				.forEach((line, i) => {
					if (COMMENT.test(line) || !call.test(line)) return;
					// A setter's own declaration line (`fun setX(…) = …`) is the
					// setter, not a caller.
					if (decl.test(line)) return;
					add(file, i, line);
				});
		}
	}
	return writes;
}

/** The per-file counts the list holds. */
export function counts(writes) {
	return Object.fromEntries(
		Object.keys(writes)
			.sort()
			.map((f) => [f, writes[f].length])
	);
}

/** Compare a scan with the list: the failure lines, empty when it holds. */
export function check(writes, allow) {
	const now = counts(writes);
	const failures = [];
	for (const file of [...new Set([...Object.keys(now), ...Object.keys(allow)])].sort()) {
		const got = now[file] ?? 0;
		const base = allow[file] ?? 0;
		if (got > base) {
			failures.push(
				`${file}: ${got} global settings writes, ${base} allowed. Use the next-shot overrides, or move it to Settings:`
			);
			for (const w of writes[file]) failures.push(`  ${w}`);
		} else if (got < base) {
			failures.push(`${file}: ${got} global settings writes, ${base} allowed. Lower the list in this change (--write).`);
		}
	}
	return failures;
}

function main(argv) {
	const here = resolve(fileURLToPath(import.meta.url), '..');
	const arg = (name) => {
		const i = argv.indexOf(name);
		return i >= 0 ? argv[i + 1] : undefined;
	};
	const root = resolve(arg('--root') ?? join(here, '..'));
	const allowPath = resolve(arg('--allow') ?? join(here, 'settings-write-guard.allow.json'));
	if (!existsSync(join(root, APP_PREFS))) {
		console.error(`::error::settings write guard: no ${APP_PREFS} under ${root}`);
		return 1;
	}
	const writes = scan(root);
	if (argv.includes('--write')) {
		writeFileSync(allowPath, `${JSON.stringify(counts(writes), null, '\t')}\n`);
		console.log(`settings write guard: wrote ${relative(process.cwd(), allowPath) || allowPath}`);
		return 0;
	}
	if (!existsSync(allowPath)) {
		console.error(`::error::settings write guard: no list at ${allowPath}`);
		return 1;
	}
	const failures = check(writes, JSON.parse(readFileSync(allowPath, 'utf8')));
	if (failures.length > 0) {
		console.error(`::error::settings write guard (#610) failed:\n${failures.join('\n')}`);
		return 1;
	}
	const total = Object.values(counts(writes)).reduce((a, b) => a + b, 0);
	console.log(`settings write guard: ${total} listed writes, none new`);
	return 0;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
	process.exit(main(process.argv.slice(2)));
}
