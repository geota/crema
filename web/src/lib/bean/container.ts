/**
 * `#lib/bean/container.js` — the containers whose empty weight the user
 * stores (#670), over the Rust core (`de1_domain::container`). The shell
 * keeps the rows ({@link BeanLibraryStore}), tombstones included; what makes
 * a container valid, its defaults and its edits are the core's.
 */
import type { Container, ContainerDraft, ContainerEdit } from '#lib/core/crema-core.js';
import { ContainerShape, UsualScale } from '#lib/core/crema-core.js';
import {
	addContainerJson,
	closeContainersJson,
	coerceContainer as wasmCoerceContainer,
	deleteContainerJson,
	editContainerJson
} from '#lib/wasm/de1_wasm.js';

export type { Container, ContainerDraft, ContainerEdit };
export { ContainerShape, UsualScale };

/** A stored container row, normalised, or `null` when it can't be one. */
export function coerceContainer(raw: unknown): Container | null {
	const out = wasmCoerceContainer(JSON.stringify(raw) ?? 'null');
	return out == null ? null : (JSON.parse(out) as Container);
}

/** Not a tombstone: listed, matched and pickable. */
export function isLiveContainer(c: Container): boolean {
	return c.deletedAt == null;
}

/** A new container from the sheet, or the reason it can't be saved. */
export function addContainer(draft: ContainerDraft, nowMs = Date.now()): ContainerEdit {
	return JSON.parse(addContainerJson(JSON.stringify(draft), nowMs)) as ContainerEdit;
}

/** `existing` with the sheet's fields, or the reason it can't be saved. */
export function editContainer(existing: Container, draft: ContainerDraft, nowMs = Date.now()): ContainerEdit {
	return JSON.parse(editContainerJson(JSON.stringify(existing), JSON.stringify(draft), nowMs)) as ContainerEdit;
}

/** `existing`'s tombstone: kept, so a merge can't bring it back. */
export function deleteContainer(existing: Container, nowMs = Date.now()): Container {
	return JSON.parse(deleteContainerJson(JSON.stringify(existing), nowMs)) as Container;
}

/** The live containers Crema may mix up with `container`: the sheet's warning, saving is allowed. */
export function closeContainers(container: Container, library: readonly Container[]): Container[] {
	const ids = JSON.parse(closeContainersJson(JSON.stringify({ container, library }))) as string[];
	return ids.flatMap((id) => library.find((c) => c.id === id) ?? []);
}
