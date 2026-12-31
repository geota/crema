<script lang="ts">
	/**
	 * Settings › Sharing › Home automation (#828): this browser publishes the
	 * DE1 to an MQTT broker on this Wi-Fi while the tab is open. Board 4 with
	 * board 1's hero and "What is published", board 2's sign-in choices, and
	 * one "Commands from your hub" switch (B4, B5).
	 *
	 * The password lives in `#lib/mqtt/credentials` (this tab session, or
	 * wrapped on this browser with Remember); it never reaches the core, a
	 * log or a backup.
	 */
	import { onMount } from 'svelte';
	import LockIcon from 'phosphor-svelte/lib/LockIcon';
	import { brokerCarry } from '#lib/mqtt/broker-carry.js';
	import { brokerUrlVerdict } from '#lib/mqtt/broker-url.js';
	import { generateBrokerPassword, passwordVault, type KeptPassword } from '#lib/mqtt/credentials.js';
	import { getMqttRuntime } from '#lib/mqtt/runtime.svelte.js';
	import { getMqttSettings, publishSettingsProblem, WEB_USERNAME, type MqttSignIn } from '#lib/mqtt/settings.svelte.js';
	import { mqttStatusLine } from '#lib/mqtt/status-line.js';
	import { toast } from '#lib/components/shared/toast.svelte.js';
	import StSectionHead from '../StSectionHead.svelte';
	import StGroup from '../StGroup.svelte';
	import StRow from '../StRow.svelte';
	import StToggle from '../StToggle.svelte';
	import StButton from '../StButton.svelte';

	const store = getMqttSettings();
	const runtime = getMqttRuntime();
	const s = $derived(store.current);

	/**
	 * The address, username and password being typed: drafts until Connect.
	 * Nothing reconnects while they are edited, and a password goes only to
	 * the broker Connect confirmed it for (#1295 review).
	 */
	let url = $state(store.current.url);
	const verdict = $derived(brokerUrlVerdict(url));
	let username = $state(store.current.username);
	/** An own password typed here, not yet kept; `null` until typed. */
	let typed = $state<string | null>(null);
	let baseTopic = $state(store.current.publish.baseTopic);
	const baseProblem = $derived(publishSettingsProblem({ ...s.publish, baseTopic }));

	/** The kept password and the broker it is for, read from the vault; never written anywhere else. */
	let kept = $state<KeptPassword | null>(null);
	/** It was confirmed for another broker than the address typed: never sent there (#827). */
	const elsewhere = $derived(kept !== null && kept.broker !== null && verdict.ok && !brokerCarry(kept.broker, verdict.url).password);
	const password = $derived(elsewhere ? null : (kept?.password ?? null));
	/** Commands went off with a change of broker or sign-in: said until they are on again. */
	let commandsWentOff = $state(false);
	let shown = $state(false);

	/** Something typed or made that Connect hasn't confirmed: Connect shows again. */
	const unconfirmed = $derived(
		url.trim() !== s.url ||
			(s.signIn === 'own' && (username.trim() !== s.username || typed !== null)) ||
			(s.signIn !== 'none' && (kept === null || !verdict.ok || kept.broker !== verdict.url))
	);

	/** A clock for the retry countdown. */
	let now = $state(Date.now());
	onMount(() => {
		void passwordVault.peek().then(async (k) => {
			kept = k;
			if (k === null && store.current.signIn === 'generated') await newPassword();
		});
		const tick = setInterval(() => (now = Date.now()), 1000);
		return () => clearInterval(tick);
	});

	const line = $derived(mqttStatusLine(runtime.link.status, runtime.waiting, s.url, runtime.link.lastCommand, s.enabled, now));
	const linked = $derived(s.enabled && !unconfirmed);

	/** Keep `next` for `broker` (`null`: not confirmed for any yet). */
	async function keep(next: string, broker: string | null, remember = store.current.remember): Promise<boolean> {
		try {
			await passwordVault.save(next, remember, broker);
			kept = { broker, password: next };
			return true;
		} catch {
			toast.error('This browser can’t encrypt the password, so it’s kept for this tab only.');
			await passwordVault.save(next, false, broker);
			kept = { broker, password: next };
			if (remember) store.update({ remember: false });
			return false;
		}
	}

	/** A new password, shown here; used once Connect confirms it for a broker. */
	async function newPassword(): Promise<void> {
		await keep(generateBrokerPassword(), null);
		shown = false;
	}

	async function chooseSignIn(signIn: MqttSignIn): Promise<void> {
		if (signIn === s.signIn) return;
		// A password made for one sign-in isn't the other's.
		passwordVault.forget();
		kept = null;
		typed = null;
		if (signIn === 'generated') await keep(generateBrokerPassword(), null);
		shown = false;
		changeBroker({ signIn });
	}

	/** Change the broker or the sign-in, and note when that turned commands off. */
	function changeBroker(change: Parameters<typeof store.update>[0]): void {
		const had = store.current.publish.commands;
		store.update(change);
		if (had) commandsWentOff = !store.current.publish.commands;
	}

	async function setRemember(remember: boolean): Promise<void> {
		if (kept !== null) await keep(kept.password, kept.broker, remember);
		store.update({ remember });
	}

	async function copyPassword(): Promise<void> {
		if (password === null) return;
		try {
			await navigator.clipboard.writeText(password);
			toast.success('Password copied');
		} catch {
			toast.error('Couldn’t copy: select the password and copy it instead.');
			shown = true;
		}
	}

	function saveBaseTopic(): void {
		if (baseProblem !== null) return;
		store.update({ publish: { baseTopic } });
	}

	function publish(change: Parameters<typeof store.update>[0]['publish']): void {
		store.update({ publish: change });
	}

	/**
	 * Confirm the address and the sign-in shown, and connect: the password
	 * is kept for this broker now, and only for it.
	 */
	async function connect(): Promise<void> {
		if (!verdict.ok) return;
		if (s.signIn !== 'none') {
			const next = s.signIn === 'own' ? (typed ?? password) : password;
			if (next === null || next.length === 0) {
				toast.error(s.signIn === 'own' ? 'Enter the password first.' : 'Make a new password for this broker first.');
				return;
			}
			await keep(next, verdict.url);
			typed = null;
		}
		changeBroker({ url: url.trim(), username: s.signIn === 'own' ? username.trim() : s.username, enabled: true });
		// The same settings with a new password still connect again.
		void runtime.apply(false, true);
	}

	function disconnect(): void {
		// Turning it off takes the entities out of Home Assistant (spec,
		// "Turning it off"): the runtime does it on the change.
		store.update({ enabled: false });
	}

	const SIGN_INS: readonly { id: MqttSignIn; title: string; sub: string }[] = [
		{ id: 'generated', title: 'Crema makes a password', sub: 'A long random password. You paste it into the broker once; nobody types it.' },
		{ id: 'own', title: 'I already have a username and password', sub: 'For a broker you set up yourself.' },
		{ id: 'none', title: 'No sign-in', sub: 'Only for a broker that allows anonymous clients on your own network.' }
	];
</script>

<StSectionHead
	eyebrow="Third-party"
	title="Home automation"
	sub="Publish the DE1 to your own MQTT broker from this browser, while this tab is open. For an always-on link, use Crema on an Android tablet."
/>

<div class={['ha-hero', `is-${line.tone}`]} role="status">
	<span class="ha-dot" aria-hidden="true"></span>
	<div class="ha-hero-text">
		<span class="ha-hero-title">{line.title}</span>
		{#if line.detail}<span class="ha-hero-detail">{line.detail}</span>{/if}
	</div>
	{#if linked}
		<StButton label="Disconnect" onClick={disconnect} />
	{:else}
		<StButton label="Connect" variant="primary" disabled={!verdict.ok} onClick={connect} />
	{/if}
</div>

<StGroup title="1 · Set up your broker" sub="On this Wi-Fi: straight to the broker's WebSocket port. No certificate, no extra software. Not encrypted on your network.">
	<div class="ha-card">
		<ol class="ha-steps">
			<li>Home Assistant › Settings › Add-ons › Mosquitto broker › Configuration › Network: check that the WebSocket port <code>1884</code> is on.</li>
			<li>Paste Home Assistant's address with <code>ws://</code> and the port: <code>ws://192.168.1.10:1884</code> or <code>ws://homeassistant.local:1884</code>.</li>
			<li>Connect. Chrome asks once to let this site reach devices on your local network: choose Allow.</li>
		</ol>
	</div>
</StGroup>

<StGroup title="2 · Connect">
	<StRow
		title="Broker address"
		sub="ws:// only for an address on your network; mqtt:// can't work in a browser. On this path the password crosses your Wi-Fi unencrypted."
	>
		{#snippet control()}
			<input
				type="url"
				class={['ha-input', 'ha-url', { 'is-invalid': url.trim().length > 0 && !verdict.ok }]}
				placeholder="ws://192.168.1.10:1884"
				aria-label="Broker address"
				spellcheck="false"
				autocomplete="off"
				bind:value={url}
			/>
		{/snippet}
		{#snippet hint()}
			{#if url.trim().length > 0 && !verdict.ok}<span class="ha-err">{verdict.reason}</span>{/if}
		{/snippet}
	</StRow>

	<div class="ha-signin" role="radiogroup" aria-label="Sign-in">
		{#each SIGN_INS as c (c.id)}
			<label class={['ha-choice', { 'is-on': s.signIn === c.id }]}>
				<input type="radio" name="mqtt-signin" checked={s.signIn === c.id} onchange={() => chooseSignIn(c.id)} />
				<span class="ha-choice-body">
					<span class="ha-choice-title">{c.title}</span>
					<span class="ha-choice-sub">{c.sub}</span>
					{#if c.id === 'generated' && s.signIn === 'generated'}
						<span class="ha-pw">
							<span class="ha-pw-text">
								{WEB_USERNAME} · {password === null ? '…' : shown ? password : '•'.repeat(password.length)}
							</span>
						</span>
						{#if elsewhere}<span class="ha-err">The password you had is for another broker. Make a new one for this one.</span>{/if}
						<span class="ha-actions">
							<StButton label={shown ? 'Hide' : 'Show'} icon={shown ? 'eye-slash' : 'eye'} onClick={() => (shown = !shown)} />
							<StButton label="Copy" icon="copy" disabled={password === null} onClick={copyPassword} />
							<StButton label="Make a new password" icon="arrows-clockwise" onClick={newPassword} />
						</span>
						<ol class="ha-steps">
							<li>In Home Assistant: Settings › People › Users › Add user. Name <code>{WEB_USERNAME}</code>, paste the password, turn on "Can only log in from the local network", leave Administrator off.</li>
							<li>Or add it to the Mosquitto add-on's <code>logins</code>.</li>
						</ol>
					{:else if c.id === 'own' && s.signIn === 'own'}
						<span class="ha-own">
							<input
								class="ha-input"
								aria-label="Username"
								placeholder="Username"
								autocomplete="off"
								spellcheck="false"
								bind:value={username}
							/>
							<input
								class="ha-input"
								type="password"
								aria-label="Password"
								placeholder={elsewhere ? 'Password for this broker' : 'Password'}
								autocomplete="off"
								value={typed ?? password ?? ''}
								oninput={(e) => (typed = e.currentTarget.value)}
							/>
						</span>
					{/if}
				</span>
			</label>
		{/each}
	</div>

	{#if s.signIn !== 'none'}
		<StRow
			title="Remember on this browser"
			sub="Off: forgotten when the tab closes. On: kept encrypted with a key this browser won't hand out. It still stops a casual look, not someone with this computer's files."
		>
			{#snippet control()}
				<StToggle on={s.remember} onChange={setRemember} label="Remember the sign-in" />
			{/snippet}
		</StRow>
	{/if}
	<div class="ha-lock">
		<LockIcon aria-hidden="true" />
		<span>The password: this tab session only, or encrypted on this browser if you tick Remember. Never in backups or exports, never sent to your other devices.</span>
	</div>
</StGroup>

<StGroup title="What is published">
	<StRow
		title="Home Assistant discovery"
		sub="The DE1 appears in Home Assistant by itself, with the entity names the DE1 dashboard card expects. Off: plain topics, for openHAB, Node-RED or your own YAML."
	>
		{#snippet control()}
			<StToggle on={s.publish.discovery} onChange={(v) => publish({ discovery: v })} label="Home Assistant discovery" />
		{/snippet}
	</StRow>
	<StRow title="Live numbers during shots" sub="Pressure, flow and weight once a second. Off: state and shot results only.">
		{#snippet control()}
			<StToggle on={s.publish.live} onChange={(v) => publish({ live: v })} label="Live numbers during shots" />
		{/snippet}
	</StRow>
	<StRow title="Include bean and profile names">
		{#snippet control()}
			<StToggle on={s.publish.includeNames} onChange={(v) => publish({ includeNames: v })} label="Include bean and profile names" />
		{/snippet}
	</StRow>
	<StRow title="Base topic" sub={`Followed by the DE1's id: ${baseTopic || 'crema'}/<id>/state.`}>
		{#snippet control()}
			<input
				class={['ha-input', 'ha-topic', { 'is-invalid': baseProblem !== null }]}
				aria-label="Base topic"
				spellcheck="false"
				autocomplete="off"
				bind:value={baseTopic}
				onchange={saveBaseTopic}
			/>
		{/snippet}
		{#snippet hint()}
			{#if baseProblem !== null}<span class="ha-err">{baseProblem}</span>{/if}
		{/snippet}
	</StRow>
</StGroup>

<StGroup title="Commands from your hub">
	<StRow
		title="Allow commands from your hub"
		sub="Wake and sleep the DE1, and pick one of your favorite profiles or recipes, never mid-shot. A recipe it picks waits for you to start it. Nothing that pours: shots, steam, water and flush stay at the machine."
	>
		{#snippet control()}
			<StToggle on={s.publish.commands} onChange={(v) => publish({ commands: v })} label="Allow commands from your hub" />
		{/snippet}
		{#snippet hint()}
			{#if commandsWentOff && !s.publish.commands}Commands are off for this broker. Turn them on again if you want them here.{/if}
		{/snippet}
	</StRow>
</StGroup>
<p class="ha-foot">Works while this tab is open and connected to the DE1.</p>

<style>
	.ha-hero {
		display: flex;
		gap: 16px;
		align-items: center;
		padding: 18px 20px;
		margin-bottom: 24px;
		border-radius: var(--radius-lg, 14px);
		background: var(--bg-surface);
		border: 1px solid rgba(var(--tint-rgb), 0.06);
	}
	.ha-hero.is-ok {
		border-color: color-mix(in srgb, var(--success) 35%, transparent);
	}
	.ha-hero.is-bad {
		border-color: color-mix(in srgb, var(--danger) 35%, transparent);
	}
	.ha-dot {
		width: 10px;
		height: 10px;
		border-radius: 50%;
		flex: none;
		background: var(--fg-3);
		box-shadow: 0 0 0 4px rgba(var(--tint-rgb), 0.08);
	}
	.is-ok .ha-dot {
		background: var(--success);
		box-shadow: 0 0 0 4px color-mix(in srgb, var(--success) 20%, transparent);
	}
	.is-bad .ha-dot {
		background: var(--danger);
		box-shadow: 0 0 0 4px color-mix(in srgb, var(--danger) 20%, transparent);
	}
	.ha-hero-text {
		flex: 1;
		min-width: 0;
		display: flex;
		flex-direction: column;
		gap: 3px;
	}
	.ha-hero-title {
		font-size: 15px;
		font-weight: 600;
		color: var(--fg-1);
	}
	.ha-hero-detail {
		font-family: var(--font-mono);
		font-size: 11px;
		color: var(--fg-3);
		overflow-wrap: anywhere;
	}
	.ha-card {
		padding: 16px 20px;
	}
	.ha-steps {
		margin: 0;
		padding-left: 20px;
		display: flex;
		flex-direction: column;
		gap: 8px;
		font-size: 13px;
		line-height: 1.5;
		color: var(--fg-2);
	}
	.ha-steps code,
	.ha-pw-text {
		font-family: var(--font-mono);
		font-size: 12px;
	}
	.ha-steps code {
		padding: 1px 6px;
		border-radius: 5px;
		background: rgba(var(--tint-rgb), 0.08);
		overflow-wrap: anywhere;
	}
	.ha-input {
		width: 220px;
		max-width: 100%;
		padding: 6px 10px;
		font-family: var(--font-mono);
		font-size: 12px;
		color: var(--fg-1);
		background: rgba(var(--tint-rgb), 0.06);
		border: 1px solid rgba(var(--tint-rgb), 0.12);
		border-radius: 6px;
		outline: none;
	}
	.ha-input:focus {
		border-color: rgba(var(--tint-rgb), 0.4);
	}
	.ha-input.is-invalid {
		border-color: var(--danger);
	}
	.ha-url {
		width: 320px;
	}
	.ha-topic {
		width: 160px;
	}
	.ha-err {
		color: var(--danger);
	}
	.ha-signin {
		display: flex;
		flex-direction: column;
		gap: 8px;
		padding: 14px 16px;
		border-top: 1px solid rgba(var(--tint-rgb), 0.05);
	}
	.ha-choice {
		display: flex;
		gap: 12px;
		align-items: flex-start;
		padding: 12px 14px;
		border-radius: var(--radius-md);
		border: 1px solid rgba(var(--tint-rgb), 0.08);
		cursor: pointer;
	}
	.ha-choice.is-on {
		border-color: color-mix(in srgb, var(--copper-500) 55%, transparent);
		background: rgba(var(--tint-rgb), 0.03);
	}
	.ha-choice input[type='radio'] {
		margin-top: 3px;
		accent-color: var(--copper-500);
	}
	.ha-choice-body {
		display: flex;
		flex-direction: column;
		gap: 8px;
		min-width: 0;
		flex: 1;
	}
	.ha-choice-title {
		font-size: 14px;
		font-weight: 600;
		color: var(--fg-1);
	}
	.ha-choice-sub {
		font-size: 12px;
		line-height: 1.45;
		color: var(--fg-3);
		margin-top: -6px;
	}
	.ha-pw {
		display: flex;
		align-items: center;
		padding: 10px 12px;
		border-radius: 8px;
		background: rgba(var(--tint-rgb), 0.06);
		overflow-wrap: anywhere;
		color: var(--fg-1);
	}
	.ha-actions,
	.ha-own {
		display: flex;
		gap: 8px;
		flex-wrap: wrap;
	}
	.ha-lock {
		display: flex;
		gap: 10px;
		align-items: center;
		margin: 0 16px 14px;
		padding: 12px 16px;
		border-radius: 12px;
		font-size: 12px;
		line-height: 1.45;
		color: var(--fg-2);
		background: color-mix(in srgb, var(--success) 7%, transparent);
		border: 1px solid color-mix(in srgb, var(--success) 22%, transparent);
	}
	.ha-lock :global(svg) {
		flex: none;
		color: var(--success);
		width: 18px;
		height: 18px;
	}
	.ha-foot {
		margin: 8px 0 0;
		font-size: 12px;
		color: var(--fg-3);
	}
</style>
