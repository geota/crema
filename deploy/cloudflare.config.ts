import { defineConfig } from 'cf/config';

// The SvelteKit build is uploaded as-is: no Worker entrypoint, bindings,
// server-side execution or paid services. Staging never owns production DNS.
export default defineConfig(({ mode }) => {
	if (mode !== undefined && mode !== 'production' && mode !== 'staging') {
		throw new Error(`Unknown deployment mode: ${mode}`);
	}
	const staging = mode === 'staging';
	return {
		worker: {
			name: staging ? 'crema-staging' : 'crema',
			compatibilityDate: '2026-12-08',
			assets: { notFoundHandling: 'single-page-application' },
			domains: staging ? [] : ['crema.maceiras.dev'],
			workersDev: staging,
			previewUrls: false
		}
	};
});
