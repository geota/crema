/**
 * The share sheet (recipes-unified §7.3, designs/recipes/model.html screen 2)
 * through the real core: the formats, what is in each file, and the three ways
 * out. Invented recipes, profiles and containers only.
 */

import '#lib/testing/dom-stubs.js';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';

const { downloadBlob } = vi.hoisted(() => ({ downloadBlob: vi.fn<(name: string, blob: Blob) => void>() }));
vi.mock('#lib/utils/download.js', () => ({ downloadBlob }));
vi.mock('$app/navigation', () => ({ goto: vi.fn(async () => {}), afterNavigate: () => {}, beforeNavigate: () => {} }));

import { initTestWasm } from '#lib/testing/test-init.js';
import { getBeanStore } from '#lib/bean/index.js';
import { ContainerShape, UsualScale } from '#lib/bean/container.js';
import { blankRecipeDoc, editRecipe, importLibrary, importPreview, mintRecipeId, type RecipeDocJson } from '#lib/brew/recipe-doc.js';
import { dismissToast, getToasts } from '#lib/components/shared/toast.svelte.js';
import { StepKindName } from '#lib/core/crema-core.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { blankProfile } from '#lib/profiles/model.js';
import { resetStorageStateForTest } from '#lib/utils/storage.js';
import RecipeShareSheet from './RecipeShareSheet.svelte';

beforeAll(async () => {
	await initTestWasm();
});

let component: ReturnType<typeof mount> | null = null;
const onClose = vi.fn<() => void>();

function open(doc: RecipeDocJson): void {
	component = mount(RecipeShareSheet, { target: document.body, props: { doc, onClose } });
	flushSync();
}
const button = (id: string) => document.querySelector<HTMLButtonElement>(`[data-testid="share-${id}"]`);
const texts = (id: string) =>
	[...document.querySelectorAll(`[data-testid="share-${id}"]`)].map((e) => e.textContent!.replace(/\s+/g, ' ').trim());
const pick = (format: string) => {
	document.querySelector<HTMLInputElement>(`input[value="${format}"]`)!.click();
	flushSync();
};

/** A shot on a custom profile, then milk in a stored jug. */
function flatWhite(): RecipeDocJson {
	const profile = { ...blankProfile(), name: 'Example profile' };
	getProfileStore().save(profile);
	getBeanStore().addContainer({ name: 'Example jug', emptyG: 342, shape: ContainerShape.Jug, usualScale: UsualScale.Any });
	const jug = getBeanStore().containers.find((c) => c.name === 'Example jug')!;
	return {
		...blankRecipeDoc(mintRecipeId(), 1),
		name: 'Example flat white',
		steps: [
			{ id: 's_shot0001', kind: 'shot', doseG: 18, profile: { type: 'profile', id: profile.id, name: profile.name } },
			{ id: 's_steam001', kind: 'steam', steamS: 28, vesselId: jug.id }
		]
	};
}

function pourOver(): RecipeDocJson {
	const doc = editRecipe(blankRecipeDoc(mintRecipeId(), 1), { type: 'addStep', content: { kind: StepKindName.Bloom, method: 'v60' } }).doc;
	return editRecipe(doc, { type: 'setName', content: { name: 'Example V60' } }).doc;
}

/** The browser's share sheet; `null` takes it away. */
function systemShare(share: ((d: ShareData) => Promise<void>) | null, takesFiles = true): void {
	Object.defineProperty(navigator, 'share', { value: share ?? undefined, configurable: true });
	Object.defineProperty(navigator, 'canShare', { value: share ? () => takesFiles : undefined, configurable: true });
}

beforeEach(() => {
	localStorage.clear();
	resetStorageStateForTest();
	onClose.mockReset();
	downloadBlob.mockReset();
	systemShare(null);
});

afterEach(() => {
	if (component) unmount(component);
	component = null;
	for (const t of getToasts()) dismissToast(t.id);
	document.body.innerHTML = '';
});

describe('the share sheet', () => {
	it('lists what is in the Crema file, its container and custom profile too', () => {
		open(flatWhite());
		expect(texts('file')).toEqual(['Example flat white.crema-recipe.json']);
		expect(texts('item')).toEqual([
			'Example flat white 2 steps',
			'Example profile custom · embedded in full',
			'Example jug · 342 g empty container ref'
		]);
	});

	it('saves the picked format, which the importer reads', async () => {
		open(flatWhite());
		pick('decenza');
		expect(texts('file')).toEqual(['Example flat white.decenza.json']);
		expect(texts('item').at(-1)).toBe('Left out pitcher');
		// Its steam comes back as a Steam step (#1241).
		expect(texts('format')[2]).not.toContain('newer Crema');
		button('save')!.click();
		const [name, blob] = downloadBlob.mock.calls[0];
		expect(name).toBe('Example flat white.decenza.json');
		const back = importPreview(await blob.text(), importLibrary([], []));
		expect(back.format).toBe('decenza');
		expect(back.needsNewerCrema).toBe(false);
		expect(onClose).toHaveBeenCalledOnce();
	});

	it("offers a hand brew in Crema's format only, and says why", () => {
		open(pourOver());
		const off = [...document.querySelectorAll<HTMLInputElement>('[data-testid="share-format"] input')].map((i) => i.disabled);
		expect(off).toEqual([false, true, true]);
		expect(texts('format')[1]).toContain('Machine recipes only');
		expect(texts('note')[0]).toContain('No other app has a format for hand-brew recipes');
	});

	it('copies the file, and says so until another format is picked', async () => {
		const writeText = vi.fn<(t: string) => Promise<void>>(async () => {});
		Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
		open(flatWhite());
		button('copy')!.click();
		await tick();
		flushSync();
		expect(JSON.parse(writeText.mock.calls[0][0]).format).toBe('crema.recipe');
		expect(texts('copy')).toEqual(['Copied']);
		pick('decaid');
		expect(texts('copy')).toEqual(['Copy']);
	});

	it('offers Share… only where the browser takes the file', () => {
		systemShare(async () => {}, false);
		open(flatWhite());
		expect(button('system')).toBeNull();
	});

	it('stays open when the person closes the system sheet', async () => {
		const share = vi.fn<(d: ShareData) => Promise<void>>().mockRejectedValueOnce(new DOMException('closed', 'AbortError'));
		share.mockResolvedValueOnce();
		systemShare(share);
		open(flatWhite());
		button('system')!.click();
		await tick();
		expect(onClose).not.toHaveBeenCalled();
		expect(getToasts()).toHaveLength(0);
		button('system')!.click();
		await vi.waitFor(() => expect(onClose).toHaveBeenCalledOnce());
		expect(share.mock.calls[1][0].files![0].name).toBe('Example flat white.crema-recipe.json');
	});
});
