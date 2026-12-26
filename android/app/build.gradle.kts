import java.time.Duration
import java.util.Properties
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit
import javax.inject.Inject
import net.mullvad.androidrust.CargoBuildTask
import org.gradle.process.ExecOperations
import org.gradle.process.ExecOutput

plugins {
    id("com.android.application")
    // AGP 9 has built-in Kotlin support — the `org.jetbrains.kotlin.android`
    // plugin is no longer applied; AGP applies Kotlin itself. The Compose and
    // serialization compiler plugins are still separate and must be applied.
    id("org.jetbrains.kotlin.plugin.compose")
    id("org.jetbrains.kotlin.plugin.serialization")
    // Builds the de1-ffi Rust crate into per-ABI .so files and stages them in
    // build/rustJniLibs/android. See the `cargo` block below.
    id("net.mullvad.rust-android")
}

// local.properties (gitignored): sdk.dir plus optional dev overrides
// (visualizerClientId, rust.cargoCommand) and release signing (release.*). Read once.
val localProps: Properties = Properties().apply {
    val f = rootProject.file("local.properties")
    if (f.exists()) f.inputStream().use { load(it) }
}

// Short git SHA stamped into BuildConfig.GIT_SHA so a crash report names the
// exact build that failed (debug builds all share versionName "0.1"). Best-effort:
// "unknown" when git is missing or this is not a git checkout (a source tarball).
// Run through providers.exec, which Gradle tracks for the configuration cache.
val gitShaExec: ExecOutput = providers.exec {
    workingDir = rootProject.projectDir
    commandLine("git", "rev-parse", "--short", "HEAD")
    isIgnoreExitValue = true
}
val gitSha: String = runCatching {
    if (gitShaExec.result.get().exitValue == 0) gitShaExec.standardOutput.asText.get().trim() else ""
}.getOrDefault("").ifEmpty { "unknown" }

// Release signing — from CI env (the release workflow base64-decodes the keystore to
// a file and exports KEYSTORE_FILE / KEYSTORE_PASSWORD / KEY_ALIAS / KEY_PASSWORD) or
// from local.properties (release.keystoreFile / .storePassword / .keyAlias /
// .keyPassword). When none are present the `release` build stays UNSIGNED.
val releaseKeystoreFile: File? = (System.getenv("KEYSTORE_FILE") ?: localProps.getProperty("release.keystoreFile"))
    ?.let { rootProject.file(it) }?.takeIf { it.exists() }
val releaseStorePassword: String? = System.getenv("KEYSTORE_PASSWORD") ?: localProps.getProperty("release.storePassword")
val releaseKeyAlias: String? = System.getenv("KEY_ALIAS") ?: localProps.getProperty("release.keyAlias")
val releaseKeyPassword: String? = System.getenv("KEY_PASSWORD") ?: localProps.getProperty("release.keyPassword")
val hasReleaseSigning = releaseKeystoreFile != null &&
    releaseStorePassword != null && releaseKeyAlias != null && releaseKeyPassword != null

android {
    namespace = "coffee.crema"
    // 37.1, the minor SDK release: Compose 1.13 (BOM 2026.11) needs it
    // (`checkDebugAarMetadata`). The CI workflows install `platforms;android-37.1`.
    compileSdk {
        version = release(37) {
            minorApiLevel = 1
        }
    }
    // NDK r30 (stable), installed via the SDK Manager ("NDK (Side by side)")
    // and preinstalled on the ubuntu-26.04 CI image. AGP's built-in default NDK
    // version differs, so without an explicit pin Gradle looks for a version
    // that isn't installed and fails with "NDK is not installed". Keep the CI
    // workflows' NDK check (ci, nightly, release) in step when bumping this.
    ndkVersion = "30.0.16248370"

    defaultConfig {
        // Published app identity — permanent once on Play. Intentionally differs
        // from `namespace` ("coffee.crema", the compile-time R/BuildConfig package):
        // AGP decouples the two, so the store id can change without a package-wide
        // source refactor. Every `coffee.crema.*` Kotlin symbol stays put.
        applicationId = "dev.maceiras.crema"
        // Teclast P25T tablet runs Android 12 (API 31); also the phone floor.
        minSdk = 31
        // AGP 9 defaults targetSdk to compileSdk, but pin it explicitly so the
        // value is unambiguous and survives a compileSdk bump.
        targetSdk = 37
        // CI derives these from the release tag (-PversionName=0.2.0 -PversionCode=<run>);
        // local/dev builds fall back to the committed defaults.
        versionCode = (project.findProperty("versionCode") as String?)?.toIntOrNull() ?: 1
        versionName = (project.findProperty("versionName") as String?) ?: "0.1"
        // Stamped into the crash report so it names the exact build that failed.
        buildConfigField("String", "GIT_SHA", "\"$gitSha\"")
        // Whether this build may try the hot water after a shot on a kind of
        // DE1 that hasn't passed its test on hardware (#864). Only the nightly
        // says true; the core refuses it everywhere else
        // (OnlyNightlyTriesUntestedWaterTest).
        buildConfigField("boolean", "MAY_TRY_UNTESTED_WATER", "false")

        // Reversed-client-id redirect scheme for the Google Drive OAuth flow,
        // overridden per build type from the resolved Drive client_id. A safe
        // never-matching default keeps the manifest valid when unconfigured.
        manifestPlaceholders["googleRedirectScheme"] = "com.googleusercontent.apps.unconfigured"
    }

    // JVM unit tests (`./gradlew :app:testFossDebugUnitTest`) for the shell logic
    // — wire assembly, fingerprint-skip decisions, formatters. They never touch
    // BLE (that needs a device); the few that need the core load its HOST build
    // (cargoBuildHostCore). Stubbed android.* calls return defaults rather than
    // throwing; the MainViewModel smoke test runs under Robolectric instead.
    testOptions {
        unitTests.isReturnDefaultValues = true
        // Robolectric (MainViewModelSmokeTest) needs the merged resources.
        unitTests.isIncludeAndroidResources = true
    }

    // Visualizer Doorkeeper application client_id (a PUBLIC client — PKCE, no
    // secret to keep). Per-environment like the web's VITE_VISUALIZER_CLIENT_ID.
    // Resolution order: -PvisualizerClientId=… → VISUALIZER_CLIENT_ID env var →
    // (debug only) visualizerClientId in the gitignored local.properties.
    // Nothing is committed; release has no baked fallback — the production OID
    // must come from the flag/env. Blank = Settings → Sharing renders
    // "not configured", same as web.
    val visualizerClientIdOverride =
        (project.findProperty("visualizerClientId") as String?)
            ?: System.getenv("VISUALIZER_CLIENT_ID")
    val visualizerClientIdDev = run {
        // local.properties is AGP-only (sdk.dir) — not auto-exposed as a Gradle
        // property, so read it explicitly.
        val f = rootProject.file("local.properties")
        if (!f.exists()) {
            ""
        } else {
            val props = Properties()
            f.inputStream().use { props.load(it) }
            props.getProperty("visualizerClientId") ?: ""
        }
    }

    // Google Drive OAuth client_id (drive.file backup) — a PUBLIC client, same
    // resolution as the Visualizer id: -PgoogleDriveClientId → GOOGLE_DRIVE_CLIENT_ID
    // env → (debug) googleDriveClientId in the gitignored local.properties.
    val googleDriveClientIdOverride =
        (project.findProperty("googleDriveClientId") as String?)
            ?: System.getenv("GOOGLE_DRIVE_CLIENT_ID")
    val googleDriveClientIdDev = run {
        val f = rootProject.file("local.properties")
        if (!f.exists()) {
            ""
        } else {
            val props = Properties()
            f.inputStream().use { props.load(it) }
            props.getProperty("googleDriveClientId") ?: ""
        }
    }

    // Two distributions of the same app (#336): `foss` (F-Droid, IzzyOnDroid,
    // GitHub) carries no Google code and signs in to Drive through the browser;
    // `play` (Google Play, GitHub) may add Google's Authorization API. The
    // variant is chosen by which source set compiles (src/foss, src/play): no
    // BuildConfig.FLAVOR branches. Both keep `dev.maceiras.crema`, as the OAuth
    // clients are keyed on package + SHA-1 and a user can swap one for the
    // other keeping their data. The shared manifest keeps the Drive redirect
    // intent filter, which both need.
    flavorDimensions += "distribution"
    productFlavors {
        create("foss") {
            dimension = "distribution"
            isDefault = true
        }
        create("play") {
            dimension = "distribution"
        }
    }

    // F-Droid and IzzyOnDroid reject the encrypted dependency block AGP signs
    // into an APK; Play reads it from the bundle.
    dependenciesInfo {
        includeInApk = false
        includeInBundle = true
    }

    // Created only when a keystore is available (CI env or local.properties) — see
    // the `hasReleaseSigning` wiring above the `android {}` block.
    signingConfigs {
        if (hasReleaseSigning) {
            create("release") {
                storeFile = releaseKeystoreFile
                storePassword = releaseStorePassword
                keyAlias = releaseKeyAlias
                keyPassword = releaseKeyPassword
                // Emit the APK Signature Scheme v4 `.apk.idsig` sidecar alongside
                // the signed APK — the incremental-install signature Obtainium and
                // fdroidcl publish/verify next to the APK.
                enableV4Signing = true
            }
        }
    }

    buildTypes {
        debug {
            isMinifyEnabled = false
            buildConfigField(
                "String",
                "VISUALIZER_CLIENT_ID",
                "\"${visualizerClientIdOverride ?: visualizerClientIdDev}\"",
            )
            buildConfigField(
                "String",
                "GOOGLE_DRIVE_CLIENT_ID",
                "\"${googleDriveClientIdOverride ?: googleDriveClientIdDev}\"",
            )
            manifestPlaceholders["googleRedirectScheme"] =
                (googleDriveClientIdOverride ?: googleDriveClientIdDev).let { cid ->
                    if (cid.endsWith(".apps.googleusercontent.com")) {
                        "com.googleusercontent.apps." + cid.removeSuffix(".apps.googleusercontent.com")
                    } else {
                        "com.googleusercontent.apps.unconfigured"
                    }
                }
        }
        release {
            // R8 + resource shrinking: the release APK was ~57 MB (dex alone was
            // ~52 MB) with this off — well past what a flat-APK repo (F-Droid,
            // IzzyOnDroid) will accept. proguard-rules.pro carries the one
            // dangerous keep set: the UniFFI-generated JNA bindings
            // (coffee.crema.core) marshal native calls by matching field/method
            // NAMES via reflection (Structure.FieldOrder, Native.register), so
            // renaming or stripping them silently corrupts the FFI boundary
            // instead of just crashing.
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
            // arm64-v8a is the only ABI this app ships (see the `cargo { targets }`
            // block below) — but JNA's aar bundles libjnidispatch.so for 6
            // architectures. Scoped to release/nightly (the shipped, size-budgeted
            // builds) rather than defaultConfig, so a debug build stays free to
            // add "x86_64" to `cargo { targets }` for a fast emulator during local
            // dev without this filter silently dropping it.
            ndk {
                abiFilters += "arm64-v8a"
            }
            // Signed when a release keystore is configured; otherwise an unsigned
            // release APK is still produced (e.g. to sign locally).
            if (hasReleaseSigning) signingConfig = signingConfigs.getByName("release")
            buildConfigField(
                "String",
                "VISUALIZER_CLIENT_ID",
                "\"${visualizerClientIdOverride ?: ""}\"",
            )
            buildConfigField(
                "String",
                "GOOGLE_DRIVE_CLIENT_ID",
                "\"${googleDriveClientIdOverride ?: ""}\"",
            )
            manifestPlaceholders["googleRedirectScheme"] =
                (googleDriveClientIdOverride ?: "").let { cid ->
                    if (cid.endsWith(".apps.googleusercontent.com")) {
                        "com.googleusercontent.apps." + cid.removeSuffix(".apps.googleusercontent.com")
                    } else {
                        "com.googleusercontent.apps.unconfigured"
                    }
                }
        }
        // Nightly / dev train (APK pipeline): the SAME app as stable —
        // dev.maceiras.crema, NOT a separate package. Inherits `release` wholesale
        // (prod OAuth clients, redirect scheme, unminified), so the only deltas are
        // a "-nightly" version marker and the signing fallback below. Built
        // per-commit from `main` by .github/workflows/nightly.yml (fast debug cargo
        // profile) and published as a rolling prerelease; because it shares the
        // release signature, Obtainium updates in place between a nightly and a
        // tagged stable release. versionCode (set by the workflow) sits far above
        // any stable semver code, so nightly→stable is a downgrade Obtainium won't
        // auto-apply — that direction needs a manual reinstall.
        create("nightly") {
            initWith(getByName("release"))
            buildConfigField("boolean", "MAY_TRY_UNTESTED_WATER", "true")
            // Mark the build as a nightly ONLY when the supplied versionName does
            // not already say so. CI passes the full nightly name
            // (`0.0.5-nightly.42+gabc1234`), and appending the suffix on top of
            // that produced `…+gabc1234-nightly` — a versionName that never
            // equalled the `crema-nightly-<name>.apk` asset it was built from, so
            // the release check flagged an "update" to the very build the user was
            // already running, forever, and never said "up to date". The suffix
            // still marks a local `assembleNightly` (versionName defaults to
            // "0.1") as off-train.
            if (!((project.findProperty("versionName") as String?) ?: "").contains("nightly")) {
                versionNameSuffix = "-nightly"
            }
            // Release-signed in CI (KEYSTORE_BASE64) so it shares a signature with
            // the tagged release; debug-signed locally so a dev build still installs.
            signingConfig =
                if (hasReleaseSigning) {
                    signingConfigs.getByName("release")
                } else {
                    signingConfigs.getByName("debug")
                }
        }
    }

    // Debug-build fault injection (`coffee.crema.faults`, DESIGN.md §7): the
    // armable injector lives in src/debug; release and nightly, the shipped
    // builds, get src/shipped's no-op twin instead, so they carry no code that
    // drops a write or a frame (ShippedHasNoFaultInjectionTest).
    sourceSets {
        getByName("release").kotlin.directories.add("src/shipped/java")
        getByName("nightly").kotlin.directories.add("src/shipped/java")
        // The relay wire fixtures are the core's (PLAN 65): the cargo tests in
        // core/de1-relay-app and the golden tests here read the same files.
        getByName("test").resources.directories.add("../../core/de1-relay-app/tests/golden")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    packaging {
        resources.excludes += "/META-INF/{AL2.0,LGPL2.1}"
        // HiveMQ's client (#827) and Netty: version stamps each module ships
        // its own copy of, GraalVM native-image configs, CDI and Dagger
        // metadata. Nothing reads them on Android.
        resources.excludes += "/META-INF/io.netty.versions.properties"
        resources.excludes += "/META-INF/INDEX.LIST"
        resources.excludes += "/META-INF/native-image/**"
        resources.excludes += "/META-INF/beans.xml"
        resources.excludes += "/META-INF/com.google.dagger_dagger.version"
    }
}

// Treat Kotlin collections as stable so list-taking composables (and
// MainUiState itself) become skippable — see compose-stability.conf for the
// full rationale (review #43d / deferred #37).
composeCompiler {
    stabilityConfigurationFiles.add(layout.projectDirectory.file("compose-stability.conf"))
}

// AGP 9 removed the `kotlinOptions {}` block from `android {}`. The Kotlin JVM
// target now comes from the built-in Kotlin integration, which defaults
// `kotlin.compilerOptions.jvmTarget` to `android.compileOptions.targetCompatibility`
// (VERSION_17 above).
kotlin {
    compilerOptions {
        // The Nordic Kotlin-BLE-Library 2.0.0-alphaNN artifacts are compiled
        // with a pre-release Kotlin compiler. By default the Kotlin compiler
        // refuses pre-release-compiled classes ("was compiled by a pre-release
        // version of Kotlin and cannot be loaded"); this flag opts in to
        // accepting them. Tied to depending on a Nordic alpha — drop this when
        // Nordic ships a stable release built against a released Kotlin.
        freeCompilerArgs.add("-Xskip-prerelease-check")
    }
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2026.12.00")
    implementation(composeBom)

    implementation("androidx.core:core-ktx:1.20.0")
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.11.0")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.11.0")
    // collectAsStateWithLifecycle — lifecycle-aware Flow collection (pauses at STOPPED).
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.11.0")

    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.compose.material3:material3")
    // Google Fonts (Newsreader / Hanken Grotesk / JetBrains Mono) for CremaTheme's
    // Type.kt. BOM-managed (no explicit version). The GMS font-provider certs ship
    // in this artifact; on a device without the provider, fonts fall back to the
    // system families and the type scale still renders.
    implementation("androidx.compose.ui:ui-text-google-fonts")
    // Navigation for the 6-destination rail + 2 pushed editors (AppNavHost).
    implementation("androidx.navigation:navigation-compose:2.10.2")
    // The home-screen widget (#824). Brings in WorkManager, which runs its drawing.
    implementation("androidx.glance:glance-appwidget:1.2.0")
    // Phosphor icons as Compose ImageVectors — the PhIcon binding in
    // CremaComponents maps each screen's kebab-case glyph name to a regular-weight
    // vector. Pure-Kotlin vector lib (no Compose-compiler version coupling). NOTE:
    // with isMinifyEnabled=false the full icon set ships in the APK; enabling R8
    // (release) prunes it to just the ~18 referenced glyphs.
    implementation("com.adamglin:phosphor-icon:1.0.0")
    // Coil 3 (Compose-native image loading) — renders bean bag photos from
    // filesDir/bean-images via AsyncImage/SubcomposeAsyncImage. Local files only,
    // so coil-network-* is intentionally NOT included. The default singleton
    // ImageLoader is used (no Application SingletonImageLoader.Factory needed).
    //
    // Coil 3.5.0 pulls kotlin-stdlib 2.4.0 — fine now the project is on the Kotlin
    // 2.4.0 compiler (reads ≤2.4.0 metadata). Keep Coil's transitive stdlib ≤ the
    // project's Kotlin, or the generated UniFFI bindings (de1_ffi.kt) won't compile.
    implementation("io.coil-kt.coil3:coil-compose:3.7.0")
    debugImplementation("androidx.compose.ui:ui-tooling")

    // UniFFI's generated Kotlin depends on JNA for the FFI calls and on
    // kotlinx-coroutines (its runtime helpers reference it).
    // NEVER drop below 5.17.0 — that was the first JNA whose Android
    // libjnidispatch.so ships 16 KB ELF page alignment, required by Android 15+ /
    // API 36+ devices + emulators (16 KB pages); older JNA fails to dlopen there.
    implementation("net.java.dev.jna:jna:5.19.1@aar")
    // 1.11.0, not 1.12.0: dependabot #175 bumped to 1.12.0, which is not
    // published on Maven Central or Google Maven (latest is 1.11.0), so
    // nothing resolved. Keep -android and -test on the same version.
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.11.0")

    // `play` only (#336): Google's Authorization API for Drive sign-in
    // (PlayAuthorizer, src/play), and Task.await for it, on the coroutines
    // version above. Proprietary, so never in `foss`: checkFossHasNoGoogle.
    "playImplementation"("com.google.android.gms:play-services-auth:22.0.0")
    "playImplementation"("org.jetbrains.kotlinx:kotlinx-coroutines-play-services:1.11.0")

    // The de1-app `CoreOutput` JSON is deserialized with kotlinx.serialization.
    // The generated `core/bindings/crema-core.kt` types are @Serializable.
    implementation("org.jetbrains.kotlinx:kotlinx-serialization-json:1.13.0")

    // Charts are hand-rolled Compose Canvas (CanvasShotChart, ProfileCurveChart) —
    // a faithful port of the web PWA's uPlot design (shared 0–10 scale, temp/weight
    // ÷10, dual-labelled axes, playhead, draggable profile curve). No chart library:
    // a 3-way bake-off (Canvas vs ComposeCharts vs Charty) found both libs are
    // index-x category plotters with no real-seconds axis, no dual axis, and no
    // plot-coordinate access (so no playhead / no editor drag). Canvas owns the
    // value→pixel transform, so the whole design is just arithmetic.

    // Nordic Kotlin-BLE-Library (central role) — the BLE stack behind
    // `NordicBleTransport`. The hand-rolled `BluetoothGatt` layer was migrated
    // onto this in the `ble-nordic-migration` work.
    //
    // This is a `2.0.0-alphaNN` release: the API is NOT stable. The version is
    // pinned exactly; bump deliberately and re-verify `NordicBleTransport`
    // against the new alpha. `client-android` already pulls `client-core-*`,
    // `core`, `core-android`, and `environment-android` transitively, but the
    // three modules the app uses directly are declared explicitly for clarity.
    //   - core               : ConnectionState and other shared types
    //   - client-android     : CentralManager.native, Peripheral, scanning
    //   - environment-android: NativeAndroidEnvironment (must be close()d)
    // Server / advertiser modules are intentionally NOT included.
    val nordicBle = "2.0.0-beta13"
    implementation("no.nordicsemi.kotlin.ble:core:$nordicBle")
    implementation("no.nordicsemi.kotlin.ble:client-android:$nordicBle")
    implementation("no.nordicsemi.kotlin.ble:environment-android:$nordicBle")
    // Tests only: Nordic's simulated radio, always at the client's version.
    testImplementation("no.nordicsemi.kotlin.ble:client-android-mock:$nordicBle")

    // Ktor — the multi-device LAN proxy (M1) and the REST clients. The PRIMARY
    // embeds a small WebSocket server (`LanRelayServer`, CIO server engine —
    // pure-Kotlin, no Netty, light on Android) so secondaries can mirror/drive
    // the DE1 over the LAN; a SECONDARY dials it as a Ktor WebSocket client.
    // Server + client sessions are both `WebSocketSession`, so ONE
    // `KtorWsFrameLink` backs both. The same framed protocol later serves the
    // PWA (M4) and a cloud relay (M5); the JSON frames ride as WS text.
    val ktor = "3.6.3"
    implementation("io.ktor:ktor-server-core:$ktor")
    implementation("io.ktor:ktor-server-cio:$ktor")
    implementation("io.ktor:ktor-server-websockets:$ktor")
    implementation("io.ktor:ktor-client-core:$ktor")
    // Every Ktor CLIENT (Visualizer, Decent, the update check, the proxy's
    // WebSocket link) runs on the OkHttp engine, all sharing one OkHttpClient
    // (net/HttpClients.kt): HTTP/2, one connection pool, and interceptors
    // that say precisely whether a failed request reached the server — what
    // the single retry policy keys on. (NOT ktor-client-android: it sits on
    // HttpURLConnection, which rejects the PATCH verb Visualizer shot-edit
    // sync needs.) Pulls OkHttp 5.x transitively — see HttpClients.kt.
    implementation("io.ktor:ktor-client-okhttp:$ktor")
    implementation("io.ktor:ktor-client-websockets:$ktor")

    // Home automation (#827): HiveMQ's MQTT 5 client, Apache-2.0, as are
    // what it pulls (RxJava 2, Netty 4.1 over TCP, JCTools, Dagger). MQTT 5
    // for Retain Handling 2 on the command topics and the Maximum Packet
    // Size; Paho's Android service is unmaintained. Pinned exactly: bump
    // deliberately and rerun the MQTT tests and the release size check.
    // Plain TCP only for now; no WebSocket module.
    implementation("com.hivemq:hivemq-mqtt-client:1.4.2")

    // JVM unit tests for pure shell logic (no device / FFI). kotlin-test mapped
    // onto the JUnit 4 runner AGP's unit-test task uses.
    testImplementation("org.jetbrains.kotlin:kotlin-test-junit:2.5.0")
    // Full reflection for tests that walk a sealed type's subclasses (the
    // machine command codec's round trip over every command).
    testImplementation("org.jetbrains.kotlin:kotlin-reflect:2.5.0")
    testImplementation("junit:junit:4.13.2")
    // Coroutine tests (runTest / virtual time), Ktor's MockEngine for the
    // HTTP clients' request shape + status mapping (tracks the Ktor version),
    // and a real HTTP stub for the retry policy / sent signal over real
    // OkHttp (tracks the OkHttp version ktor-client-okhttp brings).
    testImplementation("org.jetbrains.kotlinx:kotlinx-coroutines-test:1.11.0")
    testImplementation("io.ktor:ktor-client-mock:$ktor")
    testImplementation("com.squareup.okhttp3:mockwebserver3:5.5.1")
    // Netty's MQTT codec (#827), on the Netty version HiveMQ's client pulls:
    // a small broker in the test JVM reads exactly what the adapter sends
    // (MQTT 5 CONNECT, the will, Retain Handling 2, the DISCONNECT reason).
    testImplementation("io.netty:netty-codec-mqtt:4.2.22.Final")
    // TLS for that broker (#827); the client already ships it.
    testImplementation("io.netty:netty-handler:4.2.22.Final")
    // The desktop JNA jar (same version as the @aar above) carries the host
    // libjnidispatch, so JVM tests can load the HOST build of the Rust core
    // (cargoBuildHostCore below) — MainUiState's defaults and MainViewModel
    // construction both call into it.
    testImplementation("net.java.dev.jna:jna:5.19.1")
    // Robolectric: a real Application/Looper for the MainViewModel
    // construct-and-clear smoke test (cohort review 2026-10-25, P3-2).
    testImplementation("org.robolectric:robolectric:4.18.1")
    testImplementation("androidx.test:core:1.7.0")
    testImplementation("androidx.glance:glance-appwidget-testing:1.2.0")
    // Compose UI tests under Robolectric (Devices' tab switch, #488 follow-up
    // 23): the test rule, BOM-managed, and the empty activity it hosts
    // content in, merged into the debug manifest only.
    testImplementation(composeBom)
    testImplementation("androidx.compose.ui:ui-test-junit4")
    debugImplementation("androidx.compose.ui:ui-test-manifest")
}

// ---------------------------------------------------------------------------
// Rust / NDK integration — net.mullvad.rust-android (Mullvad fork)
// ---------------------------------------------------------------------------
// `cargoBuild` compiles the `de1-ffi` cdylib for the listed Android ABIs and
// writes `libde1_ffi.so` into build/rustJniLibs/android/<abi>/. The wiring
// below feeds that directory into AGP's `merge*JniLibFolders` tasks so it
// ships in the APK. The NDK and the Rust target must be installed (see
// android/README.md).
//
// Native-lib build profile: "debug" (fast — local dev default) or "release"
// (LTO + codegen-units=1 + opt-3, per core's [profile.release]). An explicit
// -PcargoProfile wins. Otherwise it follows the variants being built: when the
// task graph merges the JNI libs of any non-debuggable build type (release,
// nightly) the profile is "release". The debug cargo profile has overflow
// checks and debug assertions on, so a user-facing APK built with it crashes
// where web and stable wrap silently (cohort review 2026-10-25, report 01
// P1-3). Matching requested task NAMES missed `./gradlew assemble` and `build`,
// which build the shippable APKs too (final cohort review 2026-10-28, 06 #13).
// The plugin has one cargoBuild for every variant, so a mixed build (e.g.
// `assemble`) puts the release library in the debug APK as well; that only
// costs build time. CI's release and nightly jobs also pass
// -PcargoProfile=release explicitly.
val explicitCargoProfile = project.findProperty("cargoProfile") as String?
var cargoProfile: String = explicitCargoProfile ?: "debug"
gradle.taskGraph.whenReady {
    val graph = this
    if (graph.allTasks.none { it.project == project && it is CargoBuildTask }) return@whenReady
    val shippableJniMerges = android.buildTypes
        .filter { !it.isDebuggable }
        .map { "${it.name.replaceFirstChar(Char::titlecase)}JniLibFolders" }
    val shippable = graph.allTasks
        .filter { it.project == project && it.name.startsWith("merge") }
        .map { it.name }
        .filter { name -> shippableJniMerges.any { name.endsWith(it) } }
    cargoProfile = explicitCargoProfile ?: if (shippable.isNotEmpty()) "release" else "debug"
    tasks.withType<CargoBuildTask>().configureEach { profile.set(cargoProfile) }
    val why = when {
        explicitCargoProfile != null -> "-PcargoProfile"
        shippable.isNotEmpty() -> "shippable variant: ${shippable.joinToString()}"
        else -> "no shippable variant in this build"
    }
    logger.lifecycle("Rust core for the APK: cargo profile '$cargoProfile' ($why)")
}

cargo {
    // Path from this module to the Rust workspace member.
    module = "../../core/de1-ffi"
    libname = "de1_ffi"
    // de1-ffi is a Cargo *workspace member*, so `cargo` writes build output to
    // the workspace target dir (core/target), NOT <module>/target. The plugin
    // defaults to <module>/target to find the compiled .so to stage into the
    // APK; point it at the real workspace target or libde1_ffi.so never gets
    // packaged and the app crashes at load with UnsatisfiedLinkError.
    targetDirectory = "../../core/target"
    // Teclast P25T and the Pixel phone are both arm64. arm64-v8a is the only
    // ABI needed for real hardware; add "x86_64" here to also run on an emulator.
    targets = listOf("arm64")
    profile = cargoProfile
    // The crate is part of a Cargo workspace; build just this package.
    extraCargoBuildArguments = listOf("--package", "de1-ffi")
}

// Depend AGP's per-variant `merge*JniLibFolders` tasks on `cargoBuild` and
// register the plugin's output dir as an input so the freshly built `.so` is
// packaged into the APK.
val rustJniLibsDir: Directory = layout.buildDirectory.dir("rustJniLibs/android").get()
tasks.matching { it.name.matches(Regex("merge.*JniLibFolders")) }.configureEach {
    inputs.dir(rustJniLibsDir)
    dependsOn("cargoBuild")
}

// ---------------------------------------------------------------------------
// UniFFI Kotlin bindings — generated at build time from the de1-ffi cdylib
// ---------------------------------------------------------------------------
// `de1-ffi` ships a `uniffi-bindgen` binary. This task runs it against the
// arm64 cdylib `cargoBuild` produced (UniFFI reads the exported metadata from
// the compiled library) and emits the Kotlin bindings into an OutputDirectory.
//
// AGP 9 no longer accepts a `Provider` in `sourceSets { ... srcDir(...) }` for
// generated code — the Variant API's `addGeneratedSourceDirectory` is the
// supported path. It also auto-wires each variant's Kotlin compile to depend
// on this task, so no manual `dependsOn` on the compile is needed.
abstract class GenerateUniffiBindings : DefaultTask() {
    /// The de1-ffi crate source — re-run binding generation when it changes.
    @get:InputDirectory
    abstract val crateSource: DirectoryProperty

    /// The Cargo workspace root; `cargo run` executes from here.
    @get:Internal
    abstract val workspaceDir: DirectoryProperty

    /// Path to the `cargo` executable — set from `rust.cargoCommand` in
    /// `local.properties` so IDE-launched builds (no `~/.cargo/bin` on PATH)
    /// still resolve it; falls back to bare `cargo` for PATH-based CLI builds.
    @get:Internal
    abstract val cargoCommand: Property<String>

    /// The compiled cdylib `uniffi-bindgen` reads metadata from.
    @get:Internal
    abstract val library: RegularFileProperty

    /// An optional uniffi-bindgen config merged over the crate's uniffi.toml
    /// (the test bindings use it to move into their own package).
    @get:Optional
    @get:InputFile
    abstract val configFile: RegularFileProperty

    /// Where the generated Kotlin lands.
    @get:OutputDirectory
    abstract val outputDirectory: DirectoryProperty

    @get:Inject
    abstract val execOps: ExecOperations

    @TaskAction
    fun generate() {
        val outDir = outputDirectory.get().asFile
        outDir.mkdirs()
        execOps.exec {
            workingDir = workspaceDir.get().asFile
            commandLine(
                cargoCommand.get(), "run", "--package", "de1-ffi", "--bin", "uniffi-bindgen", "--",
                "generate",
                // Skip uniffi-bindgen's ktlint auto-format step: ktlint is not
                // installed, and a build/-dir generated file needs no formatting.
                // Without this, the build prints a "ktlint: No such file" warning.
                "--no-format",
                *configFile.orNull?.let { arrayOf("--config", it.asFile.absolutePath) } ?: emptyArray(),
                "--library", library.get().asFile.absolutePath,
                "--language", "kotlin",
                "--out-dir", outDir.absolutePath,
            )
        }
    }
}

// The `net.mullvad.rust-android` plugin resolves `cargo` from `rust.cargoCommand`
// in local.properties (an absolute path, so IDE-launched builds without
// ~/.cargo/bin on PATH still work). The bindgen task below is a hand-written
// task, not part of the plugin, so it must read the same value itself.
val localProperties: Properties = Properties().apply {
    val file = rootProject.file("local.properties")
    if (file.exists()) {
        file.inputStream().use { load(it) }
    }
}
val cargoExecutable: String = localProperties.getProperty("rust.cargoCommand") ?: "cargo"

val generateUniffiBindings: TaskProvider<GenerateUniffiBindings> =
    tasks.register<GenerateUniffiBindings>("generateUniffiBindings") {
        description = "Generate UniFFI Kotlin bindings for de1-ffi."
        group = "rust"
        cargoCommand.set(cargoExecutable)
        crateSource.set(layout.projectDirectory.dir("../../core/de1-ffi/src"))
        workspaceDir.set(layout.projectDirectory.dir("../../core"))
        // Read at execution, after the task graph picked the profile.
        library.set(
            layout.projectDirectory.file(
                provider { "../../core/target/aarch64-linux-android/$cargoProfile/libde1_ffi.so" },
            ),
        )
        outputDirectory.set(layout.buildDirectory.dir("generated/uniffi"))
        // uniffi-bindgen reads the cdylib that the rust plugin's cargoBuild
        // produces, so the Rust build must run first.
        dependsOn("cargoBuild")
    }

// Register the generated bindings on every variant's Kotlin source set via the
// AGP 9 Variant API (the supported replacement for `sourceSets { srcDir(...) }`).
androidComponents {
    onVariants { variant ->
        variant.sources.kotlin?.addGeneratedSourceDirectory(
            generateUniffiBindings,
            GenerateUniffiBindings::outputDirectory,
        )
    }
}

// ---------------------------------------------------------------------------
// Host build of the Rust core for JVM unit tests
// ---------------------------------------------------------------------------
// The APK carries the Android cdylib; JVM tests run on the build machine, so
// they need the same crate built for the HOST (libde1_ffi.dylib / .so). JNA
// finds it through jna.library.path. Incremental: a no-op when unchanged.
//
// The library is the build's output and every Test task's input, so a
// Rust-only change re-runs the unit tests instead of leaving them UP-TO-DATE
// or served from the build cache (final cohort review 2026-10-28, 04 P3-2).
// Its directory comes from `cargo metadata`, which honours CARGO_TARGET_DIR
// and a cargo `build.target-dir`, instead of a hard-coded core/target/debug.
val coreDir: Directory = layout.projectDirectory.dir("../../core")
val hostCoreLibrary: Provider<RegularFile> =
    providers.exec {
        workingDir = coreDir.asFile
        commandLine(cargoExecutable, "metadata", "--format-version", "1", "--no-deps")
    }.standardOutput.asText.map { json ->
        val targetDir = (groovy.json.JsonSlurper().parseText(json) as Map<*, *>)["target_directory"] as String
        layout.projectDirectory.file("$targetDir/host-test/${System.mapLibraryName("de1_ffi")}")
    }
// It is built with the `test-seeds` feature (relay v4 spec §2.11), which adds the
// deterministic `*_for_tests` relay constructors for the vector round trip
// (RelayFfiRoundTripTest). Only this host library has it: `cargoBuild` (the
// APK's arm64 library, and so the APK's bindings) never does, and CI's
// release-symbols check proves the release artifacts carry none.
val cargoBuildHostCore: TaskProvider<Exec> =
    tasks.register<Exec>("cargoBuildHostCore") {
        description = "Build de1-ffi for the host (with test-seeds), for JVM unit tests."
        group = "rust"
        workingDir = coreDir.asFile
        // The `host-test` profile (core/Cargo.toml): dev's checks, optimised code (#881).
        commandLine(cargoExecutable, "build", "--package", "de1-ffi", "--lib", "--features", "test-seeds", "--profile", "host-test")
        outputs.file(hostCoreLibrary).withPropertyName("hostCoreLibrary")
        // Cargo knows what is stale; Gradle has no view of the Rust sources.
        outputs.upToDateWhen { false }
    }

tasks.withType<Test>().configureEach {
    dependsOn(cargoBuildHostCore)
    inputs.files(cargoBuildHostCore.map { it.outputs.files })
        .withPropertyName("hostCoreLibrary")
        .withPathSensitivity(PathSensitivity.NONE)
    // ScreenActionsTest reads these; no build output changes with them.
    inputs.dir(coreDir.dir("conformance/actions"))
        .withPropertyName("screenActions")
        .withPathSensitivity(PathSensitivity.RELATIVE)
    // Unit tests run on a Java 21 JVM: the Nordic BLE library ships Java 21
    // bytecode, which MainViewModelSmokeTest loads under Robolectric. The
    // app itself still compiles to Java 17 (compileOptions above).
    javaLauncher = javaToolchains.launcherFor { languageVersion = JavaLanguageVersion.of(21) }
    // Set at execution: the library's content is the input above, so its
    // machine-specific path stays out of the cache key.
    doFirst {
        systemProperty("jna.library.path", hostCoreLibrary.get().asFile.parentFile.absolutePath)
    }
    // A save refused by the load floor fails the test that made it (SaveFloor).
    systemProperty("crema.strictSaves", "true")
    // The size and timing reports run their full sweeps only when asked (#881):
    // `./gradlew … -Pcrema.measure`.
    if (providers.gradleProperty("crema.measure").isPresent) systemProperty("crema.measure", "true")
    // A failure prints its whole exception, causes and suppressed ones
    // included, so CI's log names what leaked into an UncaughtExceptionsBeforeTest
    // (#530, #532: the leak sits in a suppressed exception of another class).
    testLogging {
        events(org.gradle.api.tasks.testing.logging.TestLogEvent.FAILED)
        exceptionFormat = org.gradle.api.tasks.testing.logging.TestExceptionFormat.FULL
        showCauses = true
        showStackTraces = true
    }
    // testLogging prints no suppressed exceptions, and an UncaughtExceptionsBeforeTest
    // (a coroutine failure leaked by an earlier test) carries its causes only as
    // suppressed ones: print them, so the log names the leak.
    addTestListener(object : TestListener {
        override fun beforeSuite(suite: TestDescriptor) {}
        override fun afterSuite(suite: TestDescriptor, result: TestResult) {}
        override fun beforeTest(testDescriptor: TestDescriptor) {}
        override fun afterTest(testDescriptor: TestDescriptor, result: TestResult) {
            for (e in result.exceptions) for (s in e.suppressed) {
                logger.lifecycle("${testDescriptor.className} > ${testDescriptor.name}: suppressed ${s.stackTraceToString().prependIndent("    ")}")
            }
        }
    })
    // A test still running after three minutes is named, with every thread's stack
    // in its JVM, or a hang says only that the task ran out of time. The test runs
    // on, so a slow one still passes. From outside the JVM, it covers every class.
    var jcmd = ""
    // Now, as the watch's own thread may not ask Gradle for it.
    doFirst { jcmd = javaLauncher.get().metadata.installationPath.file("bin/jcmd").asFile.path }
    addTestListener(object : TestListener {
        private val limitMin = 3L
        private val watches = ConcurrentHashMap<TestDescriptor, ScheduledFuture<*>>()
        private val clock = Executors.newSingleThreadScheduledExecutor { r ->
            Thread(r, "test hang watch").apply { isDaemon = true }
        }

        override fun beforeSuite(suite: TestDescriptor) {}
        override fun beforeTest(testDescriptor: TestDescriptor) {
            watches[testDescriptor] = clock.schedule({ report(testDescriptor) }, limitMin, TimeUnit.MINUTES)
        }
        override fun afterTest(testDescriptor: TestDescriptor, result: TestResult) {
            watches.remove(testDescriptor)?.cancel(false)
        }
        override fun afterSuite(suite: TestDescriptor, result: TestResult) {
            if (suite.parent == null) clock.shutdownNow()
        }

        private fun report(test: TestDescriptor) {
            // The suite above a test's class is its JVM's, "Gradle Test Executor 3", which that JVM's command line names too.
            val worker = generateSequence(test.parent) { it.parent }.map { it.name }.firstOrNull { it.startsWith("Gradle Test Executor ") }
            val stacks = runCatching {
                // This build's own JVMs only: another build on the machine has the same names.
                val pid = ProcessHandle.current().descendants().toList()
                    .single { p -> worker != null && p.info().commandLine().orElse("").trimEnd(' ', '\'').endsWith(worker) }.pid()
                val dump = ProcessBuilder(jcmd, "$pid", "Thread.print").redirectErrorStream(true).start()
                dump.inputStream.bufferedReader().readText()
            }.getOrElse { "no stacks: $it" }
            logger.lifecycle("HANG? ${test.className} > ${test.name} still running after $limitMin minutes in $worker\n$stacks")
        }
    })
    // A hang fails the run instead of holding CI for hours (#310 A5: a store-lock
    // deadlock hung the android job for over two; the suite takes about 21 minutes).
    timeout.set(Duration.ofMinutes(40))
    // Every class in a fork shares its test JVM, and Gradle's default heap is 512 MB.
    // ShotHistorySizeTest alone fills that (the 1000-shot single file and the
    // 5,000-row design size: 480 MB live after a full GC), so after the rest of
    // the suite it ran out, and a CI job hung until the timeout. A bounded heap
    // with room for it, and an out-of-memory error ends the worker at once
    // (the task fails naming the executor) instead of leaving threads stuck.
    maxHeapSize = "2g"
    jvmArgs("-XX:+ExitOnOutOfMemoryError")
    // Test classes split across parallel JVMs, each with the heap above: one
    // per two cores, at most four (two on a 4-core CI runner, 4 GB of heap of
    // its 16 GB). The suite ran in one JVM for over ten minutes on CI. Each
    // Robolectric test gets its own app directories, and the plain JVM tests
    // only read fixtures, so the forks share no files.
    maxParallelForks = (Runtime.getRuntime().availableProcessors() / 2).coerceIn(1, 4)
}

// ---------------------------------------------------------------------------
// Test-only UniFFI bindings for the relay vector round trip (AC-22)
// ---------------------------------------------------------------------------
// The APK's bindings come from the arm64 library, which has no `*_for_tests`
// constructors, so the unit tests can't reach them through those. This task
// generates a second, complete set from the host library (built with
// `test-seeds` above) into its own package, `coffee.crema.core.testseeds`
// (uniffi-test-bindings.toml), and adds it to the UNIT-TEST sources only. Both
// sets load the same host library; de1-ffi has no callback interfaces, so
// they don't contend for registrations.
val generateUniffiTestBindings: TaskProvider<GenerateUniffiBindings> =
    tasks.register<GenerateUniffiBindings>("generateUniffiTestBindings") {
        description = "Generate test-seeds UniFFI Kotlin bindings (unit tests only)."
        group = "rust"
        cargoCommand.set(cargoExecutable)
        crateSource.set(layout.projectDirectory.dir("../../core/de1-ffi/src"))
        workspaceDir.set(coreDir)
        library.set(hostCoreLibrary)
        configFile.set(layout.projectDirectory.file("uniffi-test-bindings.toml"))
        outputDirectory.set(layout.buildDirectory.dir("generated/uniffi-test"))
        dependsOn(cargoBuildHostCore)
    }

androidComponents {
    onVariants { variant ->
        (variant as? com.android.build.api.variant.HasUnitTest)?.unitTest?.sources?.kotlin?.addGeneratedSourceDirectory(
            generateUniffiTestBindings,
            GenerateUniffiBindings::outputDirectory,
        )
    }
}

// ---------------------------------------------------------------------------
// The F-Droid guard (#336 §7): the `foss` build carries no Google code
// ---------------------------------------------------------------------------
// F-Droid and IzzyOnDroid take only the `foss` APK, and promise no Google Play
// services. This fails when the foss release compile or runtime classpath holds
// any module from Google's proprietary groups (a `compileOnly` one too), or when
// a source file any foss variant can compile imports one: every `src/*` but
// `src/play*` and the test source sets. Only `src/play` may. CI runs it, and
// every foss release build depends on it.
val googleOnlyPrefixes = listOf(
    "com.google.android.gms",
    "com.google.firebase",
    "com.google.android.play",
    "com.google.mlkit",
    "com.google.android.libraries",
    "com.google.android.datatransport",
    "com.google.android.ump",
)

abstract class CheckFossHasNoGoogle : DefaultTask() {
    /** Every module the foss release build compiles against or ships, as `classpath: group:name:version`. */
    @get:Input
    abstract val modules: ListProperty<String>

    /** The sources a foss variant can compile. */
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val sources: ConfigurableFileCollection

    @get:Input
    abstract val prefixes: ListProperty<String>

    @TaskAction
    fun check() {
        val prefixes = prefixes.get()
        fun google(name: String) = prefixes.any { name == it || name.startsWith("$it.") || name.startsWith("$it:") }
        val badModules = modules.get().filter { google(it.substringAfter(": ")) }
        val importLine = Regex("""^\s*import\s+([\w.]+)""")
        val badImports = sources.files.sorted().flatMap { file ->
            file.readLines().mapIndexedNotNull { i, line ->
                importLine.find(line)?.groupValues?.get(1)?.takeIf(::google)?.let { "${file.path}:${i + 1}: $it" }
            }
        }
        if (badModules.isEmpty() && badImports.isEmpty()) return
        throw GradleException(
            buildString {
                appendLine("The foss build must carry no Google Play services, Firebase or Play code (#336).")
                badModules.forEach { appendLine("  $it") }
                badImports.forEach { appendLine("  $it") }
                append("Move it to src/play and a playImplementation dependency.")
            },
        )
    }
}

/** Every module [configuration] resolves, as `configuration: group:name:version`. */
fun resolvedModules(configuration: String): Provider<List<String>> =
    configurations.named(configuration).flatMap { cfg ->
        cfg.incoming.resolutionResult.rootComponent.map { root ->
            val seen = mutableSetOf<String>()
            fun walk(c: org.gradle.api.artifacts.result.ResolvedComponentResult) {
                for (dep in c.dependencies) {
                    val next = (dep as? org.gradle.api.artifacts.result.ResolvedDependencyResult)?.selected ?: continue
                    val id = next.moduleVersion?.let { "${it.group}:${it.name}:${it.version}" } ?: next.id.displayName
                    if (seen.add(id)) walk(next)
                }
            }
            walk(root)
            seen.sorted().map { "$configuration: $it" }
        }
    }

val checkFossHasNoGoogle: TaskProvider<CheckFossHasNoGoogle> = tasks.register<CheckFossHasNoGoogle>("checkFossHasNoGoogle") {
    description = "Fail if the foss build would carry Google Play services, Firebase or Play code."
    group = "verification"
    prefixes.set(googleOnlyPrefixes)
    modules.addAll(resolvedModules("fossReleaseCompileClasspath"))
    modules.addAll(resolvedModules("fossReleaseRuntimeClasspath"))
    sources.from(
        fileTree("src") {
            include("**/*.kt", "**/*.java")
            exclude("play*/**", "test*/**", "androidTest*/**")
        },
    )
}

// A local `assembleFossRelease` trips it too, not only CI.
tasks.matching { it.name == "preFossReleaseBuild" }.configureEach { dependsOn(checkFossHasNoGoogle) }
