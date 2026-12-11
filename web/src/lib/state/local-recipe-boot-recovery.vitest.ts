import { afterEach, beforeEach, test, vi } from 'vitest';
import { blockedInboxAfterKill } from './local-recipe-inbox-kit.js';

const { bootHistoryDb } = vi.hoisted(() => ({ bootHistoryDb: vi.fn() }));
vi.mock('#lib/history-db/start.js', async (importOriginal) => ({
	...(await importOriginal<typeof import('#lib/history-db/start.js')>()),
	bootHistoryDb,
	stagedBootActive: () => false
}));

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test('an ordinary page delivers the backlog a killed recipe page left before it takes writer admission', async () => {
	await blockedInboxAfterKill(bootHistoryDb, 'an ordinary page');
});
