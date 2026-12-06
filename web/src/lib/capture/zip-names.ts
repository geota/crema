/**
 * `#lib/capture/zip-names.js` — entry names for the captures zip (#885).
 * Two shots finished in the same second share a stamp; the second would
 * replace the first in the zip. The next free name takes `-2`, `-3` …
 */

/** `name` if not yet in `taken`, else `stem-2.ext`, `stem-3.ext` …; the name returned is added to `taken`. */
export function nextFreeName(name: string, taken: Set<string>): string {
	const dot = name.lastIndexOf('.');
	const stem = dot > 0 ? name.slice(0, dot) : name;
	const ext = dot > 0 ? name.slice(dot) : '';
	let candidate = name;
	for (let n = 2; taken.has(candidate); n++) candidate = `${stem}-${n}${ext}`;
	taken.add(candidate);
	return candidate;
}
