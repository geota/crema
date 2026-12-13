type AdvertisementOutcome = 'advertised' | 'timeout' | 'aborted' | 'unavailable';

interface AdvertisementWait {
	readonly outcome: AdvertisementOutcome;
	readonly watched: boolean;
}

/** Watch for the first advertisement, including a bound on watch startup. */
export async function waitForAdvertisement(
	device: BluetoothDevice,
	signal: AbortSignal,
	timeoutMs: number,
	onAdvertisement?: (event: Event) => void
): Promise<AdvertisementWait> {
	if (signal.aborted) return { outcome: 'aborted', watched: false };
	if (typeof device.watchAdvertisements !== 'function') return { outcome: 'unavailable', watched: false };

	const watch = new AbortController();
	let watching = false;
	let finish!: (outcome: AdvertisementOutcome) => void;
	const outcome = new Promise<AdvertisementOutcome>((resolve) => (finish = resolve));
	const onAdvert = (event: Event): void => {
		if (signal.aborted) return;
		finish('advertised');
		onAdvertisement?.(event);
	};
	const onAbort = (): void => {
		finish('aborted');
		watch.abort();
	};
	const timer = setTimeout(() => finish('timeout'), timeoutMs);
	device.addEventListener('advertisementreceived', onAdvert, { once: true });
	signal.addEventListener('abort', onAbort);
	try {
		void device.watchAdvertisements({ signal: watch.signal }).then(
			() => {
				watching = true;
			},
			() => finish('unavailable')
		);
		const result = await outcome;
		return { outcome: result, watched: watching && device.watchingAdvertisements !== false };
	} catch {
		return { outcome: 'unavailable', watched: false };
	} finally {
		clearTimeout(timer);
		device.removeEventListener('advertisementreceived', onAdvert);
		signal.removeEventListener('abort', onAbort);
		watch.abort();
	}
}
