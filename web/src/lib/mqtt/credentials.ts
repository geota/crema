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

/** Where the password is kept, and the box that wraps a remembered one. */
export interface PasswordVault {
	/** The stored password, or `null` (none, or a remembered one whose key is gone). */
	load(): Promise<string | null>;
	/**
	 * Keep `password`: in this tab session, or wrapped on this browser when
	 * `remember`. The other place is cleared. Throws the secret box's
	 * `SecretBoxUnavailableError` (nothing is stored then).
	 */
	save(password: string, remember: boolean): Promise<void>;
	/** Forget it everywhere. */
	forget(): void;
}

export function createPasswordVault(box: SecretBox = defaultBox): PasswordVault {
	return {
		async load() {
			const inSession = session()?.getItem(SESSION_PASSWORD_KEY);
			if (inSession) return inSession;
			const stored = local()?.getItem(REMEMBERED_PASSWORD_KEY);
			return stored ? box.unwrap(stored) : null;
		},
		async save(password, remember) {
			if (remember) {
				const wrapped = await box.wrap(password);
				local()?.setItem(REMEMBERED_PASSWORD_KEY, wrapped);
				session()?.removeItem(SESSION_PASSWORD_KEY);
			} else {
				session()?.setItem(SESSION_PASSWORD_KEY, password);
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
