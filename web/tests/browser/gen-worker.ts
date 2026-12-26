/**
 * The app's history Worker, seeing only its own test's records. Tests that
 * share one OPFS (`listFiles` in `fixtures.ts`) keep apart by folder number,
 * and a Worker takes the highest folder a record names as the history
 * (`authority.ts`): another test's would be newer than its own. So the other
 * folders' published names are left out of the root's listing, and the
 * done-record is a file of the test's own. Its folder is the Worker's `name`.
 */
import { DONE_RECORD_NAME, PUBLISHED_PREFIX } from '../../src/lib/history-db/names.ts';
import '../../src/lib/history-db/worker.ts';

const own = `${PUBLISHED_PREFIX}${self.name}-`;
interface Dir {
	keys(): AsyncIterable<string>;
	getFileHandle(name: string, o?: { create?: boolean }): Promise<FileSystemFileHandle>;
}
const dir = FileSystemDirectoryHandle.prototype as unknown as Dir;
const { keys, getFileHandle } = dir;
dir.keys = async function* (this: Dir) {
	for await (const name of keys.call(this)) if (!name.startsWith(PUBLISHED_PREFIX) || name.startsWith(own)) yield name;
};
dir.getFileHandle = function (this: Dir, name, o) {
	return getFileHandle.call(this, name === DONE_RECORD_NAME ? `${name}-${self.name}` : name, o);
};
