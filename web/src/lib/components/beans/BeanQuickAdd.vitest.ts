/**
 * Quick add (#621): a new bag from the core's blank bag (250 g, tracked, the
 * roast date blank), made the active bag and not a favourite, with "Added and
 * made active · Undo" (Undo goes back to the bag that was active).
 */
import '#lib/testing/dom-stubs.js';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { coerceBean, getBeanStore } from '#lib/bean/index.js';
import { getToasts } from '#lib/components/shared/toast.svelte.js';
import { PickRefusal, type PickRequest } from '#lib/core/crema-core.js';
import { bootedRecipeApp } from '#lib/state/app-boot.svelte.js';
import BeanQuickAdd from './BeanQuickAdd.svelte';

vi.mock('$app/navigation', () => ({ goto: vi.fn() }));

vi.mock('#lib/state/app-boot.svelte.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/state/app-boot.svelte.js')>()),
	bootedRecipeApp: vi.fn(() => null)
}));

const library = getBeanStore();
let host: ReturnType<typeof mount> | null = null;

beforeEach(() => {
	library.clearAll();
	library.upsertBean({ ...coerceBean({ id: 'bean:old', name: 'Old bag' })!, bagSize: 250, remaining: 40 });
	library.setActiveBean('bean:old');
});
afterEach(() => {
	if (host) unmount(host);
	host = null;
	document.body.innerHTML = '';
	vi.mocked(bootedRecipeApp).mockReturnValue(null);
});

function open(): { onClose: ReturnType<typeof vi.fn> } {
	const onClose = vi.fn();
	host = mount(BeanQuickAdd, { target: document.body, props: { onClose, onOpenFull: vi.fn() } });
	flushSync();
	return { onClose };
}

function type(input: HTMLInputElement, value: string): void {
	input.value = value;
	input.dispatchEvent(new Event('input', { bubbles: true }));
	flushSync();
}

describe('BeanQuickAdd', () => {
	it('starts from the core blank bag: 250 g and no roast date', () => {
		open();
		const date = document.querySelector<HTMLInputElement>('input[type="date"]')!;
		expect(date.value).toBe('');
		expect(document.body.textContent).toContain('250');
	});

	async function add(name: string): Promise<void> {
		const { onClose } = open();
		const inputs = [...document.querySelectorAll<HTMLInputElement>('input.bn-fld-input, input')];
		type(inputs[0], name);
		const roaster = inputs.find((i) => i !== inputs[0] && i.type !== 'date')!;
		type(roaster, 'Onyx');
		const save = [...document.querySelectorAll('button')].find((b) => b.textContent?.includes('Save'))!;
		save.click();
		await vi.waitFor(() => expect(onClose).toHaveBeenCalled());
	}

	it('is a pick like any other: refused, the bag is added and not made active', async () => {
		const asked: PickRequest[] = [];
		vi.mocked(bootedRecipeApp).mockReturnValue({
			localRecipeView: null,
			commitPick: (request: PickRequest) => {
				asked.push(request);
				return { kind: 'refused', content: { reason: PickRefusal.Shot, message: 'Finish the current shot first' } };
			}
		} as never);
		await add('Refused');
		const added = library.beans.find((b) => b.name === 'Refused')!;
		expect(asked).toMatchObject([{ target: 'bag', id: added.id, bagChangesProfile: false }]);
		expect(library.activeBeanId).toBe('bean:old');
		const said = getToasts().map((t) => t.message);
		expect(said).toEqual(expect.arrayContaining(['Finish the current shot first', 'Added']));
		expect(said).not.toContain('Added and made active');
	});

	it('saves a 250 g tracked bag, makes it active, not a favourite, and Undo goes back', async () => {
		await add('Gesha');

		const added = library.beans.find((b) => b.name === 'Gesha')!;
		expect(added).toBeTruthy();
		expect(added.bagSize).toBe(250);
		expect(added.remaining).toBe(250);
		expect(added.roastedOn).toBeNull();
		expect(added.favourite).toBe(false);
		expect(library.activeBeanId).toBe(added.id);

		const t = getToasts().find((x) => x.message === 'Added and made active')!;
		expect(t.action?.label).toBe('Undo');
		t.action!.run();
		expect(library.activeBeanId).toBe('bean:old');
		expect(library.getBean(added.id)).toBeTruthy();
	});
});
