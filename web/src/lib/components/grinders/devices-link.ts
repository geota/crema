/**
 * `devices-link` — where the Devices page lives (#488): today's Scale route,
 * with `?tab=grinder` for the Grinder tab. One place, so Brew's picker, the
 * phone swap sheet, the bag editor and Settings link the same way.
 */
import { resolve } from '$app/paths';

export type DevicesTab = 'scale' | 'grinder' | 'probe';

/** The Devices page, on `tab`. */
export function devicesHref(tab: DevicesTab = 'scale'): string {
	const base = resolve('/scale');
	return tab === 'grinder' ? `${base}?tab=grinder` : base;
}

/** Devices › Scale's Containers card (#670). */
export const CONTAINERS_ID = 'containers';
export function containersHref(): string {
	return `${devicesHref()}#${CONTAINERS_ID}`;
}

/** The tab a Devices URL names: `?tab=grinder`, else Scale. */
export function devicesTabOf(params: { get(name: string): string | null }): DevicesTab {
	const tab = params.get('tab');
	return tab === 'grinder' || tab === 'probe' ? tab : 'scale';
}

/** The parts of a URL that say which page and tab it names. */
export interface PageLocation {
	pathname: string;
	searchParams: { get(name: string): string | null };
}

/** Is `pathname` the Devices page? */
export function isDevicesPath(pathname: string): boolean {
	return pathname === resolve('/scale');
}
