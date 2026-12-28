/**
 * The screensaver's photo rows (SS3, #841): the linked folder's states and
 * buttons, the copied folder's row, and the slideshow strip's marks. A real
 * library over a folder in memory.
 */
import { afterEach, describe, expect, it } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { SaverPhotoLibrary, type SaverPhotoLibraryDeps } from '#lib/saver/photo-library.svelte.js';
import SaverPhotoRows from './SaverPhotoRows.svelte';
import SaverAllowChip from '#lib/saver/SaverAllowChip.svelte';

const notFound = () => new DOMException('none', 'NotFoundError');

/** A folder of files in memory, enough for the library's listing. */
function folderOf(name: string, files: Record<string, number>) {
	const entries = new Map(
		Object.entries(files).map(([n, lastModified]) => [
			n,
			{ kind: 'file', name: n, getFile: async () => new File([`pixels of ${n}`], n, { lastModified }) }
		])
	);
	const dir = {
		kind: 'directory',
		name,
		permission: 'granted' as PermissionState,
		entries,
		async *values() {
			yield* entries.values();
		},
		queryPermission: async () => dir.permission,
		requestPermission: async () => (dir.permission = 'granted'),
		getFileHandle: async (n: string) => {
			const f = entries.get(n);
			if (!f) throw notFound();
			return f;
		}
	};
	return dir;
}

function libraryWith(dir: ReturnType<typeof folderOf> | null, over: SaverPhotoLibraryDeps = {}) {
	return new SaverPhotoLibrary({
		handles: {
			get: async () => (dir ?? undefined) as unknown as FileSystemDirectoryHandle | undefined,
			set: async () => {},
			clear: async () => {}
		},
		privateFiles: async () => undefined,
		showDirectoryPicker: async () => dir as unknown as FileSystemDirectoryHandle,
		decode: async () => new Blob(['webp'], { type: 'image/webp' }),
		persist: null,
		now: () => new Date(2026, 11, 16, 7, 31).getTime(),
		...over
	});
}

// jsdom has no object URLs, and Vitest's own can't read its blobs.
URL.createObjectURL = () => 'blob:thumbnail';
URL.revokeObjectURL ??= () => {};

let component: ReturnType<typeof mount> | null = null;
afterEach(() => {
	if (component) unmount(component);
	component = null;
	document.body.innerHTML = '';
});

function render(library: SaverPhotoLibrary, which: typeof SaverPhotoRows | typeof SaverAllowChip = SaverPhotoRows): HTMLElement {
	const target = document.createElement('div');
	document.body.appendChild(target);
	component = mount(which, { target, props: { library } });
	flushSync();
	return target;
}

const buttons = (el: HTMLElement) => [...el.querySelectorAll('button')].map((b) => b.textContent?.trim());

describe('SaverPhotoRows, a linked folder', () => {
	it('names the folder, its count and the time it was checked, with its buttons and the strip', async () => {
		const dir = folderOf('Pictures/Crema', { 'photo-01.jpg': 1, 'photo-02.jpg': 2 });
		const library = libraryWith(dir);
		await library.load();
		const el = render(library);
		expect(el.textContent).toContain('Folder · Pictures/Crema');
		expect(el.textContent).toMatch(/2 photos · checked 7:31( AM)?/);
		expect(buttons(el)).toEqual(['Change', 'Check now', 'Forget']);
		expect(el.textContent).toContain('Install Crema');
		expect([...el.querySelectorAll('.saver-thumb img')].map((i) => i.getAttribute('alt'))).toEqual([
			'photo-02.jpg',
			'photo-01.jpg'
		]);

		dir.entries.set('photo-03.jpg', {
			kind: 'file',
			name: 'photo-03.jpg',
			getFile: async () => new File(['x'], 'photo-03.jpg', { lastModified: 3 })
		});
		await library.refresh();
		flushSync();
		await library.settled();
		flushSync();
		expect(el.textContent).not.toContain('unavailable');
		expect(el.textContent).toMatch(/3 photos · checked 7:31( AM)? · 1 new/);
		expect(el.querySelectorAll('.saver-badge')).toHaveLength(1);
		const seen = [...el.querySelectorAll('button')].find((b) => b.textContent?.includes('Mark new photos seen'));
		seen?.click();
		flushSync();
		expect(el.querySelectorAll('.saver-badge')).toHaveLength(0);
	});

	it('offers Choose folder when none is chosen', async () => {
		const library = libraryWith(null);
		await library.load();
		const el = render(library);
		expect(el.textContent).toContain('Choose a folder under Pictures');
		expect(buttons(el)).toEqual(['Choose folder']);
	});

	it('asks for Allow when the permission lapsed; the Brew chip asks too', async () => {
		const dir = folderOf('Pictures/Crema', { 'photo-01.jpg': 1 });
		dir.permission = 'prompt';
		const library = libraryWith(dir);
		await library.load();
		const el = render(library);
		expect(buttons(el)).toEqual(['Allow', 'Change', 'Forget']);
		unmount(component!);

		const chip = render(library, SaverAllowChip);
		expect(chip.textContent).toContain('Screensaver folder');
		chip.querySelector('button')!.click();
		await library.settled();
		await new Promise((r) => setTimeout(r, 0));
		flushSync();
		expect(library.folder.kind).toBe('ready');
		expect(chip.querySelector('button')).toBeNull();
	});

	it('says when the folder is gone or empty', async () => {
		const dir = folderOf('Pictures/Crema', {});
		const library = libraryWith(dir);
		await library.load();
		const el = render(library);
		expect(el.textContent).toContain('No photos in Pictures/Crema');
		dir.values = async function* () {
			throw notFound();
		};
		await library.refresh();
		flushSync();
		expect(el.textContent).toContain('Folder not found · Choose again');
		expect(buttons(el)).toEqual(['Choose again', 'Forget']);
	});
});

describe('SaverPhotoRows, a copied folder', () => {
	it('offers Import a folder, or says why the browser can’t keep photos', async () => {
		const library = libraryWith(null, { showDirectoryPicker: null });
		await library.load();
		const el = render(library);
		expect(el.textContent).toContain("This browser can't keep photos for Crema");
		expect(buttons(el)).toEqual([]);
	});
});
