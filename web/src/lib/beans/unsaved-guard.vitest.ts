/**
 * Every web editor asks before its draft is dropped (#602, #649): each
 * `*Editor.svelte` and `*EditPage.svelte` uses {@link guardUnsavedChanges}
 * (or, for a modal, a `requestClose()` check), and none wires a close
 * handler straight to `onClose`. A new editor fails here until it does, or
 * until it is listed below with the reason it keeps no draft of its own.
 *
 * Each guarded editor also has a component test that changes every field,
 * leaves without saving, and checks the stores are unchanged
 * (`#lib/testing/edit-every-field.js`).
 */

import { readdirSync, readFileSync, statSync } from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';

const SRC = path.resolve('src');

/** Components named like editors that hold no draft of their own. */
const NOT_DRAFT_EDITORS: Record<string, string> = {
	'lib/components/beans/BagGrindsEditor.svelte': "a block of the bag editor's draft (onChange); no exit of its own",
	'lib/components/profiles/ProfileCurveEditor.svelte': "the profile editor's chart; edits go to its draft (onEdit)",
	'lib/components/settings/ScheduleEditor.svelte': 'a settings section: every change is stored at once, no draft'
};

function editors(dir = SRC): string[] {
	return readdirSync(dir).flatMap((name) => {
		const full = path.join(dir, name);
		if (statSync(full).isDirectory()) return editors(full);
		return /(Editor|EditPage)\.svelte$/.test(name) ? [path.relative(SRC, full)] : [];
	});
}

const read = (rel: string): string => readFileSync(path.join(SRC, rel), 'utf-8');

describe('every web editor guards its draft', () => {
	const all = editors().sort();

	it('finds the editors', () => {
		expect(all).toContain('lib/components/brewlog/RecipeEditor.svelte');
		expect(all).toContain('lib/components/beans/BeanEditPage.svelte');
	});

	for (const rel of all.filter((f) => !(f in NOT_DRAFT_EDITORS))) {
		it(`${rel} asks before dropping unsaved changes`, () => {
			const src = read(rel);
			expect(/guardUnsavedChanges\(|requestClose\(/.test(src), 'uses guardUnsavedChanges or requestClose()').toBe(
				true
			);
			expect(src, 'no close handler bypasses the check').not.toMatch(/=\{\s*onClose\s*\}/);
		});
	}

	it('the exempt list names only editors that exist and have no exit to guard', () => {
		for (const rel of Object.keys(NOT_DRAFT_EDITORS)) {
			expect(all, `${rel} is gone: drop it from the list`).toContain(rel);
			expect(read(rel), `${rel} closes: it needs the guard`).not.toMatch(/\bonClose\b|\bgoto\(/);
		}
	});
});
