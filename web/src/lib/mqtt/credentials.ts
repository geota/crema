/**
 * `#lib/mqtt/credentials.js` — the broker password, kept by the shell only
 * (spec "Credentials › Web", #828). The core never sees it.
 *
 *  - By default it lives in `sessionStorage`: it survives a reload and is
 *    forgotten when the tab closes.
 *  - With "Remember on this browser" it is wrapped by `secret-box.ts`
 *    (AES-GCM under a non-extractable key in IndexedDB) and the ciphertext
 *    goes to `localStorage`. That stops a casual look or a storage dump, not
 *    someone with this browser profile's files.
 *
 * Never in a backup or an export (`#lib/stores/registry`), never logged,
 * never relayed. A factory reset removes both keys with every other
 * `crema.*` key.
 */
import { formatBrokerPassword } from '#lib/wasm/de1_wasm.js';
import { secretBox as defaultBox, type SecretBox } from '#lib/security/secret-box.js';

/** sessionStorage: the password for this tab session. */
export const SESSION_PASSWORD_KEY = 'crema.mqtt.session.v1';
/** localStorage: the password wrapped by the secret box ("Remember"). */
export const REMEMBERED_PASSWORD_KEY = 'crema.mqtt.remembered.v1';

/** The bytes of a password Crema makes (the core's `PASSWORD_CHARS`). */
const PASSWORD_BYTES = 20;

function session(): Storage | null {
	try {
		return typeof sessionStorage === 'undefined' ? null : sessionStorage;
	} catch {
		return null;
	}
}

function local(): Storage | null {
	try {
		return typeof localStorage === 'undefined' ? null : localStorage;
	} catch {
		return null;
	}
}

/** A new password from `crypto.getRandomValues`, in the core's format (`xxxx-xxxx-xxxx-xxxx-xxxx`). */
export function generateBrokerPassword(): string {
	return formatBrokerPassword(crypto.getRandomValues(new Uint8Array(PASSWORD_BYTES)));
}

/**
 * A kept password and the broker it is for: the address it was confirmed
 * for with Connect, or `null` while it waits for one (made, not yet used).
 */
export interface KeptPassword {
	readonly broker: string | null;
	readonly password: string;
}

/** Where the password is kept, and the box that wraps a remembered one. */
export interface PasswordVault {
	/**
	 * The password for `broker`, or `null`: none, one kept for another
	 * broker (or none yet), or a remembered one whose key is gone. A
	 * password never goes to an address it wasn't confirmed for.
	 */
	load(broker: string): Promise<string | null>;
	/** What is kept, whichever broker it is for: the page shows it. */
	peek(): Promise<KeptPassword | null>;
	/**
	 * Keep `password` for `broker` (`null`: for none yet): in this tab
	 * session, or wrapped on this browser when `remember`. The other place
	 * is cleared. Throws the secret box's `SecretBoxUnavailableError`
	 * (nothing is stored then).
	 */
	save(password: string, remember: boolean, broker: string | null): Promise<void>;
	/** Forget it everywhere. */
	forget(): void;
}

/** A stored entry, or `null` for anything else (an older form, a hand edit). */
function keptOf(text: string | null): KeptPassword | null {
	if (!text) return null;
	try {
		const v = JSON.parse(text) as unknown;
		if (v === null || typeof v !== 'object') return null;
		const { broker, password } = v as Record<string, unknown>;
		if (typeof password !== 'string' || password.length === 0) return null;
		if (broker !== null && typeof broker !== 'string') return null;
		return { broker, password };
	} catch {
		return null;
	}
}

export function createPasswordVault(box: SecretBox = defaultBox): PasswordVault {
	async function peek(): Promise<KeptPassword | null> {
		const inSession = keptOf(session()?.getItem(SESSION_PASSWORD_KEY) ?? null);
		if (inSession) return inSession;
		const stored = local()?.getItem(REMEMBERED_PASSWORD_KEY);
		// Wrapped whole, so the broker it is for can't be edited apart from it.
		return stored ? keptOf(await box.unwrap(stored)) : null;
	}
	return {
		async load(broker) {
			const kept = await peek();
			return kept !== null && kept.broker !== null && kept.broker === broker ? kept.password : null;
		},
		peek,
		async save(password, remember, broker) {
			const entry = JSON.stringify({ broker, password });
			if (remember) {
				const wrapped = await box.wrap(entry);
				local()?.setItem(REMEMBERED_PASSWORD_KEY, wrapped);
				session()?.removeItem(SESSION_PASSWORD_KEY);
			} else {
				session()?.setItem(SESSION_PASSWORD_KEY, entry);
				local()?.removeItem(REMEMBERED_PASSWORD_KEY);
			}
		},
		forget() {
			session()?.removeItem(SESSION_PASSWORD_KEY);
			local()?.removeItem(REMEMBERED_PASSWORD_KEY);
		}
	};
}

/** The app's vault. */
export const passwordVault: PasswordVault = createPasswordVault();
