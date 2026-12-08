# Deployment — Cloudflare Workers Static Assets

Crema's web shell is a static PWA hosted by an **assets-only Worker** named `crema`, at **<https://crema.maceiras.dev>**. There is no Worker script, server-side application, database, or other binding. Static requests and bandwidth are free on Workers Free. Preserve the production origin: browser history, settings, permissions, and installed PWAs belong to it.

## Release deployment

Cut a release with `scripts/cut-release.sh` (see its header):

```bash
scripts/cut-release.sh 0.1.0 -m "Short user-facing note."
# review and merge the release-notes PR
scripts/cut-release.sh --tag 0.1.0
```

The tag runs `.github/workflows/release.yml`. Its `web (pwa)` job:

1. Stamps the release version in `web/package.json` and runs `pnpm build` (two Rust WASM bundles, SQLite, Vite and adapter-static), using `VITE_VISUALIZER_CLIENT_ID`.
2. Zips `web/build` as a GitHub Release artifact.
3. Installs the pinned `cf` CLI from `deploy/package-lock.json` and validates that exact build using `npm run check` (no credentials or upload).
4. With credentials present, runs `npm run deploy` in `deploy/`. No further build runs; deployment credentials are not supplied to app build tools or dependency installation.

An ordinary push/merge to `main` never deploys. After a live upload the release job compares production responses and headers with the exact build. Manual release workflow runs build artifacts only unless explicitly supplied `web_deploy_version` on `main`:

```bash
gh workflow run release.yml --ref main -f web_deploy_version=0.10.0-web.1
```

## Redeploy an existing published artifact

For a hosting-only change or a deliberate web rollback, use the main-only `.github/workflows/redeploy-web.yml` workflow. It downloads the exact published stable web ZIP, verifies the supplied SHA-256, deploys it with the same pinned CLI and release secrets, and checks the live response bytes and headers. It does not rebuild, tag a release, publish Android, or upload to Play.

```bash
# Choose the intended stable release, and inspect/record its digest first.
tag=v0.13.0
gh release view "$tag" --json assets --jq '.assets[] | select(.name | endswith(".zip")) | {name,digest}'
# Replace the placeholder with the independently verified 64-character digest.
digest='REPLACE_WITH_SHA256'
gh workflow run redeploy-web.yml --ref main -f release_tag="$tag" -f sha256="$digest"
```

Both publish workflows serialize their production web jobs. A rollback of the app code cannot roll back browser-local data or reverse schema migrations; verify upgrade/downgrade compatibility before deploying an older release.

### GitHub secrets

`CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID` belong in the `release` environment (only `main` and `v*` tags); `VITE_VISUALIZER_CLIENT_ID` is a repository secret.

| Secret | Purpose |
|---|---|
| `VITE_VISUALIZER_CLIENT_ID` | Production Doorkeeper Client UID from <https://visualizer.coffee/oauth/applications>, baked into the web bundle. |
| `CLOUDFLARE_API_TOKEN` | Scoped Workers deployment token: Workers Scripts edit for the account, and permissions needed to manage Workers custom domains/routes in the production zone. Verify with a real deployment. |
| `CLOUDFLARE_ACCOUNT_ID` | Selects the Cloudflare account for deployment. |

Keep credentials and the OAuth client UID out of git. No Workers Paid subscription or paid bindings are required.

## Manual build and deploy

Use a clean checkout of the intended commit. Node must meet `cf@1.0.0`'s engine requirements (Node 26.12 or newer within 26.x, or supported 22/24 releases). The repo uses Node 26. Rust, pnpm, wasm-pack and a clang/llvm-ar with a wasm32 backend are required for the app build. On macOS install LLVM with `zb install llvm` (Apple's clang has no wasm32 backend); on Linux the script finds the installed LLVM toolchain. See `core/de1-history-wasm/README.md`.

```bash
cd web
npm pkg set version="0.0.9+$(git rev-parse --short=8 HEAD)" # current release + commit
pnpm install --frozen-lockfile
VITE_VISUALIZER_CLIENT_ID=<prod-uid> pnpm build
cd ../deploy
npm ci --ignore-scripts --no-audit --no-fund
npx --no-install cf auth login # once, or use scoped token/account environment variables
npm run check
npm run deploy:staging # crema-staging, workers.dev only; no production DNS
```

Use staging for a browser smoke test: HTTP headers, SPA direct navigation and refresh, JS/WASM MIME types, offline start and update handling. Never test using real user history on staging. A production OAuth redirect is not registered there; use a separate development OAuth client for OAuth tests.

After staging approval, use the **same build**:

```bash
npm run deploy -- --message "Manual release"
```

`deploy/cloudflare.config.ts` defines separate production and staging modes. Production attaches the existing custom domain; staging cannot attach it. No `--force` is used. Keep the release artifact to redeploy if necessary; previous Worker versions can also be rolled back within Cloudflare's version-retention period. A web-code rollback does not rewind browser-local data. Never clear origin storage for deployment.

## Verification

- `npm run check` from `deploy/`: assets-only dry run, no upload.
- `node deploy/verify.mjs https://<staging-or-production-host> web/build` from the repo root: check the served root, SPA navigation and JS/WASM/manifest/service-worker assets against the exact build, including MIME types and headers.
- `pnpm test:pwa` in `web/` checks offline and update behavior. Test actual hosting in a disposable browser profile, including updating from the previous build, before a cutover.
- Preserve production HTTPS hostname and paths, OAuth redirect compatibility, `_headers`, DNS and TLS. Cloudflare's version retention does not guarantee that an older open page can fetch old hashed assets after deployment.

Inspect Worker deployments in the dashboard or use `cf cli search "list deployments of a Worker"` and the returned command's help. Do not delete previous versions or resources to fix a deploy failure.

## Local development

Use `web/.env.local` (gitignored):

```bash
cp web/.env.example web/.env.local
$EDITOR web/.env.local # paste the DEV Client UID, separate from prod
cd web && pnpm dev
```

Use separate Doorkeeper applications for dev and production; do not add localhost or staging redirect URIs to the production OAuth app.

## Files

| Path | Purpose |
|---|---|
| `.github/workflows/release.yml` | Tagged release and explicit main hotfix deployment. |
| `.github/workflows/ci.yml` | Credential-free build and deploy dry-run; never deploys. |
| `deploy/cloudflare.config.ts` | Assets-only configuration, production hostname and staging isolation. |
| `deploy/package.json`, `deploy/package-lock.json` | Pinned separate deployment CLI. |
| `deploy/verify.mjs` | HTTP checks against an exact build. |
| `web/static/_headers` | Security and cache headers copied into `web/build`. |
| `web/vite.config.ts` | Static adapter, SPA fallback, resource CSP and PWA build. |

References: [cf projects](https://developers.cloudflare.com/cf/projects/), [cf CI](https://developers.cloudflare.com/cf/ci/), [static asset billing](https://developers.cloudflare.com/workers/static-assets/billing-and-limitations/), [version skew](https://developers.cloudflare.com/workers/versions-and-deployments/version-skew/).
