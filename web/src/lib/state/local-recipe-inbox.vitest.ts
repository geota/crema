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

test('shots pulled while a failed cut blocks delivery reach the inbox through the live ingress and land after a process kill', async () => {
	await blockedInboxAfterKill(bootHistoryDb, 'the recipe page');
});
