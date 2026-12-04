// Unit check for scripts/changelog.mjs (#765): `node --test scripts/changelog.test.mjs`.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { assemble, problems } from './changelog.mjs';

const CHANGELOG = `# Changelog

Preamble.

## [Unreleased]

### Added

- **Old thing** — already here.

### Fixed

- **Old fix** — already here.

## [0.13.0] — 2026-11-27

### Added

- **Released** — stays put.
`;

test('fragments fold under their headings, in type order, and the release stays put', () => {
	const out = assemble(CHANGELOG, [
		{ name: 'a-feature.added.md', text: '- **New thing** — two lines\n  of text.\n' },
		{ name: 'b-fix.fixed.md', text: '- **New fix** — fixed.\n' },
		{ name: 'c-removal.removed.md', text: '- **Gone** — removed.\n' }
	]);
	assert.equal(
		out,
		`# Changelog

Preamble.

## [Unreleased]

### Added

- **Old thing** — already here.
- **New thing** — two lines
  of text.

### Removed

- **Gone** — removed.

### Fixed

- **Old fix** — already here.
- **New fix** — fixed.

## [0.13.0] — 2026-11-27

### Added

- **Released** — stays put.
`
	);
});

test('an empty Unreleased section, or none at all, takes the fragments', () => {
	const empty = assemble('# Changelog\n\n## [Unreleased]\n\n## [0.1.0] — x\n\n- old\n', [
		{ name: 'x.changed.md', text: '- **Changed** — this.\n' }
	]);
	assert.equal(empty, '# Changelog\n\n## [Unreleased]\n\n### Changed\n\n- **Changed** — this.\n\n## [0.1.0] — x\n\n- old\n');
	const none = assemble('# Changelog\n\n## [0.1.0] — x\n\n- old\n', [
		{ name: 'x.fixed.md', text: '- **Fixed** — this.\n' }
	]);
	assert.equal(none, '# Changelog\n\n## [Unreleased]\n\n### Fixed\n\n- **Fixed** — this.\n\n## [0.1.0] — x\n\n- old\n');
});

test('no fragments leave the changelog as it is', () => {
	assert.equal(assemble(CHANGELOG, []), CHANGELOG);
});

test('a fragment is named <slug>.<type>.md and holds only bullets', () => {
	assert.deepEqual(problems('dose-slot.added.md', '- **A** — b\n  c\n\n- **D** — e\n'), []);
	assert.equal(problems('Dose Slot.added.md', '- x\n').length, 1);
	assert.match(problems('dose.feature.md', '- x\n')[0], /isn't one of/);
	assert.match(problems('dose.added.md', '  \n')[0], /empty/);
	assert.match(problems('dose.added.md', '### Added\n- x\n')[0], /bullet/);
	assert.match(problems('dose.added.md', 'Some prose.\n')[0], /bullet/);
});
