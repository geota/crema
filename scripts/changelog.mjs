#!/usr/bin/env node
// Changelog fragments (#765, owner decision X17): each PR with a user-facing
// change adds `changelog.d/<slug>.<type>.md` instead of editing the top of
// CHANGELOG.md, which every parallel PR used to conflict on. At release the
// fragments are folded into CHANGELOG.md's "## [Unreleased]" section, under
// their "### <Type>" heading, and deleted (scripts/cut-release.sh runs it;
// `just changelog` does the same by hand).
//
//   node scripts/changelog.mjs check      validate every fragment (CI, pre-push)
//   node scripts/changelog.mjs assemble   fold them into CHANGELOG.md, delete them
//
// A fragment's name is `<slug>.<type>.md`: the slug is lowercase letters,
// digits and dashes (the PR's topic or number), the type one of TYPES. Its
// body is one or more Markdown bullets in CHANGELOG.md's style, a
// continuation line indented by two spaces. See changelog.d/README.md.

import { readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

/** The fragment types, in the order CHANGELOG.md lists their sections. */
export const TYPES = ['added', 'changed', 'deprecated', 'removed', 'fixed', 'security'];

const NAME = /^[a-z0-9][a-z0-9-]*\.([a-z]+)\.md$/;

/** The section heading for a fragment `type`: "Added", "Fixed", … */
export function heading(type) {
	return type[0].toUpperCase() + type.slice(1);
}

/**
 * The problems with fragment `name` holding `text`, as messages (none: it's
 * good).
 */
export function problems(name, text) {
	const out = [];
	const m = NAME.exec(name);
	if (!m) {
		out.push(`${name}: name it <slug>.<type>.md (slug: lowercase letters, digits, dashes)`);
	} else if (!TYPES.includes(m[1])) {
		out.push(`${name}: type "${m[1]}" isn't one of ${TYPES.join(', ')}`);
	}
	const lines = text.replace(/\r\n/g, '\n').split('\n');
	if (!lines.some((l) => l.trim() !== '')) {
		out.push(`${name}: empty`);
		return out;
	}
	let inBullet = false;
	for (const [i, line] of lines.entries()) {
		if (line.trim() === '') continue;
		if (line.startsWith('- ')) {
			inBullet = true;
		} else if (inBullet && line.startsWith('  ')) {
			// A continuation of the bullet above.
		} else {
			out.push(
				`${name}:${i + 1}: every entry is a "- " bullet (a continuation line indented by two spaces); no headings`
			);
			break;
		}
	}
	return out;
}

/** The fragment files in `dir`, sorted, README aside. */
export function fragments(dir) {
	let names;
	try {
		names = readdirSync(dir);
	} catch {
		return [];
	}
	return names
		.filter((n) => n.endsWith('.md') && n !== 'README.md')
		.sort()
		.map((name) => ({ name, text: readFileSync(join(dir, name), 'utf8') }));
}

/**
 * `changelog` with `frags` folded into its "## [Unreleased]" section: each
 * fragment's bullets appended under its "### <Type>" heading (made, in TYPES
 * order, when missing). The section is made under the preamble when missing.
 */
export function assemble(changelog, frags) {
	const byType = new Map();
	for (const { name, text } of frags) {
		const type = NAME.exec(name)[1];
		const body = text.replace(/\r\n/g, '\n').trim();
		byType.set(type, [...(byType.get(type) ?? []), body]);
	}
	if (byType.size === 0) return changelog;

	const lines = changelog.split('\n');
	let start = lines.findIndex((l) => /^## \[Unreleased\]/.test(l));
	if (start < 0) {
		// Under the preamble: before the first version section, or at the end.
		const first = lines.findIndex((l) => /^## \[/.test(l));
		const at = first < 0 ? lines.length : first;
		lines.splice(at, 0, '## [Unreleased]', '');
		start = at;
	}
	let end = lines.findIndex((l, i) => i > start && /^## \[/.test(l));
	if (end < 0) end = lines.length;

	// The section's own lines, split into its preamble and "### " parts.
	const section = lines.slice(start + 1, end);
	const parts = new Map();
	const order = [];
	let current = null;
	const preamble = [];
	for (const line of section) {
		const h = /^### (.+?)\s*$/.exec(line);
		if (h) {
			current = h[1].toLowerCase();
			if (!parts.has(current)) {
				parts.set(current, []);
				order.push(current);
			}
			continue;
		}
		(current === null ? preamble : parts.get(current)).push(line);
	}
	for (const [type, bodies] of byType) {
		if (!parts.has(type)) {
			parts.set(type, []);
			order.push(type);
		}
		// A tight list, as CHANGELOG.md writes it: no blank line between
		// entries.
		const body = parts.get(type);
		while (body.length && body[body.length - 1].trim() === '') body.pop();
		for (const b of bodies) body.push(...b.split('\n').filter((l) => l.trim() !== ''));
	}
	// Known types in TYPES order, any other heading after them as it was.
	order.sort((a, b) => {
		const ia = TYPES.indexOf(a);
		const ib = TYPES.indexOf(b);
		return (ia < 0 ? TYPES.length : ia) - (ib < 0 ? TYPES.length : ib);
	});
	const out = [...preamble];
	while (out.length && out[out.length - 1].trim() === '') out.pop();
	out.push('');
	for (const type of order) {
		const body = parts.get(type);
		while (body.length && body[0].trim() === '') body.shift();
		while (body.length && body[body.length - 1].trim() === '') body.pop();
		out.push(`### ${heading(type)}`, '', ...body, '');
	}
	return [...lines.slice(0, start + 1), ...out, ...lines.slice(end)].join('\n');
}

function main(argv) {
	const root = fileURLToPath(new URL('..', import.meta.url));
	const dir = join(root, 'changelog.d');
	const frags = fragments(dir);
	const bad = frags.flatMap(({ name, text }) => problems(name, text));
	if (bad.length) {
		for (const p of bad) console.error(`changelog: ${p}`);
		return 1;
	}
	if (argv[0] === 'check') {
		console.log(`changelog: ${frags.length} fragment(s), all good`);
		return 0;
	}
	if (argv[0] === 'assemble') {
		const path = join(root, 'CHANGELOG.md');
		writeFileSync(path, assemble(readFileSync(path, 'utf8'), frags));
		for (const { name } of frags) rmSync(join(dir, name));
		console.log(`changelog: folded ${frags.length} fragment(s) into CHANGELOG.md`);
		return 0;
	}
	console.error('usage: node scripts/changelog.mjs check|assemble');
	return 2;
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
	process.exit(main(process.argv.slice(2)));
}
