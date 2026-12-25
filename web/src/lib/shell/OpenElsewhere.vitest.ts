import { afterEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import OpenElsewhere from './OpenElsewhere.svelte';

describe('OpenElsewhere (#1334)', () => {
	let component: ReturnType<typeof mount> | null = null;
	afterEach(() => {
		if (component) unmount(component);
		component = null;
		document.body.innerHTML = '';
	});

	it('says Crema is open in another tab and reloads on tap', () => {
		const onReload = vi.fn();
		const target = document.body.appendChild(document.createElement('div'));
		component = mount(OpenElsewhere, { target, props: { onReload } });
		flushSync();
		expect(target.querySelector('h1')?.textContent).toBe('Crema is open in another tab');
		expect(target.querySelector('[role="status"]')).not.toBeNull();
		[...target.querySelectorAll('button')].find((b) => b.textContent?.includes('Try again'))?.click();
		expect(onReload).toHaveBeenCalledTimes(1);
	});
});
