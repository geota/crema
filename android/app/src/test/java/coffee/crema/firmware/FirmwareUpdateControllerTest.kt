package coffee.crema.firmware

import coffee.crema.ble.De1BleManager
import coffee.crema.core.FirmwareChannel
import coffee.crema.core.FirmwareLabel
import coffee.crema.core.FirmwareArtifact
import coffee.crema.core.FirmwareImageCheck
import coffee.crema.core.FirmwareImageError
import coffee.crema.core.FirmwareImageErrorNotInManifestInner
import coffee.crema.core.FlashBlocker
import coffee.crema.core.FlashFailure
import coffee.crema.core.FlashFailureVerifyFailedInner
import coffee.crema.core.FlashPhase
import coffee.crema.core.FlashShellConditions
import coffee.crema.core.FlashStatus
import coffee.crema.core.FlashStep
import coffee.crema.core.offeredFirmware
import coffee.crema.core.preselectedFirmware
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.withContext
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.Json
import kotlin.test.Test
import kotlin.test.assertContains
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** The flow's gating (web `firmware-update.vitest.ts` parity) + its copy. */
@OptIn(ExperimentalCoroutinesApi::class)
class FirmwareUpdateControllerTest {
    private fun artifact(build: UInt, label: FirmwareLabel, channel: FirmwareChannel) = FirmwareArtifact(
        id = "de1-$build", build = build, label = label, channel = channel, channels = listOf(channel),
        urls = listOf("https://fast.decentespresso.com/x/$build"), byteLength = 16u, sha256 = "a".repeat(64),
        boardMarker = 0xDE100001u, bodyByteCount = 1u, cpuByteCount = 1u, chunkCount = 1u,
        releaseNotes = "", provenance = "",
    )
    private val older = artifact(1333u, FirmwareLabel.Older, FirmwareChannel.Stable)
    private val stable = artifact(1358u, FirmwareLabel.Stable, FirmwareChannel.Nightly)
    private val decenza = artifact(1359u, FirmwareLabel.NightlyDecenza, FirmwareChannel.NightlyDecenza)

    private fun status(
        phase: FlashPhase,
        canCancel: Boolean = true,
        locks: Boolean = true,
        canExit: Boolean = false,
        eraseSettling: Boolean = false,
    ) = FlashStatus(
        phase = phase, artifact = stable, targetBuild = 1358u, chunksTotal = 10u, chunksAcked = 3u,
        percent = 30f, etaIsEstimate = false, elapsedSeconds = 60u, canCancel = canCancel, locksWrites = locks,
        eraseSettling = eraseSettling, canExit = canExit, verifyUnconfirmed = false, machineRestarted = false,
        linkUp = false,
        identityUnknown = false,
    )

    /** A core whose status / cancel / restore answers are set per test. */
    private class StubCore(
        val blockerList: List<FlashBlocker> = emptyList(),
        var current: FlashStatus? = null,
        val cancelTo: FlashStatus? = null,
    ) : FlashCorePort {
        var starts = 0
        var cancels = 0
        var exits = 0
        val restores = mutableListOf<Pair<UInt, Boolean>>()
        private fun now() = FlashStep(emptyList(), current)
        override fun blockers(conditions: FlashShellConditions) = blockerList
        val started = mutableListOf<Pair<Byte, String>>()
        override fun start(image: ByteArray, confirmedId: String, conditions: FlashShellConditions, nowMs: Long): FlashStep {
            starts++
            started += image[0] to confirmedId
            return now()
        }
        override fun onWriteAck(nowMs: Long) = now()
        override fun onWriteFailed(message: String, nowMs: Long) = now()
        override fun onFwMap(data: ByteArray, nowMs: Long) = now()
        override fun onReadFailed(nowMs: Long) = now()
        override fun tick(nowMs: Long) = now()
        val linkMachines = mutableListOf<String>()
        val bound = mutableListOf<Pair<UInt, String>>()
        override fun linkRestored(nowMs: Long, machine: String): FlashStep {
            linkRestores++
            linkMachines += machine
            return now()
        }
        override fun bindMachine(serial: UInt, linkId: String) { bound += serial to linkId }
        override fun cancel(nowMs: Long): FlashStep {
            cancels++
            current = cancelTo
            return now()
        }
        override fun dismiss(): Boolean = (current?.locksWrites != true).also { if (it) current = null }
        override fun exit(): Boolean {
            exits++
            current = null
            return true
        }
        override fun status(nowMs: Long) = now()
        override fun restoreAwaiting(build: UInt, unconfirmed: Boolean, nowMs: Long): FlashStep {
            restores += build to unconfirmed
            return now()
        }
        val holdRestores = mutableListOf<Pair<UInt, Long>>()
        var linkRestores = 0
        override fun restoreEraseHold(build: UInt, holdMsLeft: Long, nowMs: Long): FlashStep {
            holdRestores += build to holdMsLeft
            return now()
        }
        val verifyRestores = mutableListOf<Pair<UInt, Long>>()
        override fun restoreVerifying(build: UInt, holdMsLeft: Long, nowMs: Long): FlashStep {
            verifyRestores += build to holdMsLeft
            return now()
        }
    }

    private object NoIo : FlashIoPort {
        override suspend fun write(target: coffee.crema.core.WriteTarget, data: ByteArray) = Unit
        override suspend fun readFwMap() = ByteArray(7)
        override suspend fun subscribeFwMap(onFrame: (ByteArray) -> Unit) = Unit
        override suspend fun awaitQuiet() = true
        override fun setExclusive(on: Boolean) = Unit
    }

    private class MemoryMarkers(var value: FlashMarker? = null) : AwaitingMarkerStore {
        override fun read() = value
        override fun write(marker: FlashMarker) { value = marker }
        override fun clear() { value = null }
    }

    private fun TestScope.controller(
        installed: UInt? = 1333u,
        core: StubCore = StubCore(),
        fetcher: FirmwareFetcher = FirmwareFetcher { _, _, _ -> error("unreachable") },
        check: FirmwareImageCheck = FirmwareImageCheck(ok = false, byteLength = 0u, sha256 = "", error = FirmwareImageError.BengleImage),
        markers: AwaitingMarkerStore? = null,
        onRelease: () -> Unit = {},
        machineId: () -> String? = { null },
        linkUp: () -> Boolean = { false },
        wall: () -> Long = { 1_000_000L },
        restoreRunning: () -> Boolean = { false },
        validate: (ByteArray) -> FirmwareImageCheck = { check },
    ) = FirmwareUpdateController(
        scope = this,
        core = core,
        catalog = object : FirmwareCatalog {
            override fun offered() = listOf(older, stable, decenza)
            override fun preselected(installed: UInt?) = preselectedFirmware(installed)
            override fun validate(image: ByteArray) = validate(image)
        },
        fetcher = fetcher,
        conditions = { FlashShellConditions(true, true, false, true) },
        installedBuild = { installed },
        markers = markers,
        onRelease = onRelease,
        machineId = machineId,
        wallClock = wall,
        linkUp = linkUp,
        restoreRunning = restoreRunning,
        driverFactory = { onStatus -> FirmwareFlashDriver(core, NoIo, backgroundScope, { 0L }, onStatus = onStatus) },
    )

    @Test
    fun opensOnTheAlphaWarningAndNeedsIUnderstand() = runTest {
        val c = controller()
        c.open(); runCurrent()
        assertEquals(FlowStep.Warning, c.ui.value.step)
        c.acceptWarning()
        assertEquals(FlowStep.Warning, c.ui.value.step)
        c.setAcknowledged(true)
        c.acceptWarning()
        assertEquals(FlowStep.Choose, c.ui.value.step)
    }

    @Test
    fun decenzas1359IsListedButNeverPreselected() = runTest {
        val builds = listOf(1238u, 1333u, 1337u, 1341u, 1342u, 1346u, 1352u, 1356u, 1358u, 1359u, 1363u, 1400u)
        for (installed in builds + null) {
            val c = controller(installed = installed); c.open(); runCurrent()
            // Nothing selected on a build newer than all of Decent's, or not read yet.
            val opensOn = if (installed == null || installed == 1359u || installed == 1400u) null else 1358u
            assertEquals(opensOn, c.ui.value.selected?.build, "$installed")
            assertTrue(decenza in c.ui.value.artifacts)
        }
    }

    @Test
    fun beforeItIsChosen1359SaysWhatItIsAndWhereItComesFrom() {
        val listed = Json.decodeFromString(ListSerializer(FirmwareArtifact.serializer()), offeredFirmware())
        assertEquals(
            listOf("Build 1333 · Older build", "Build 1358 · Stable", "Build 1359 · Nightly (Decenza)"),
            listed.map { "Build ${it.build} · ${buildLabel(it.label)}" },
        )
        val pinned = listed.last()
        for (words in listOf("Pre-release.", "start hot water within 5 seconds after a shot", "early build", "Decent made for the Decenza app", "isn't on Decent's channels", "Decenza's GitHub")) {
            assertContains(pinned.releaseNotes, words)
        }
    }

    @Test
    fun aMissing1359SaysSoAndNothingStarts() = runTest {
        val core = StubCore()
        val asked = mutableListOf<String>()
        val gone = controller(core = core, fetcher = { url, _, _ -> asked += url; throw FirmwareHttpException(404) })
        gone.open(); runCurrent()
        gone.select(decenza.id)
        gone.download(); runCurrent()
        assertEquals(decenza.urls, asked)
        assertEquals(FlowStep.Source, gone.ui.value.step)
        assertEquals(
            "Decenza’s GitHub no longer has the file for build 1359. Nothing was written to your DE1.",
            gone.ui.value.sourceProblem,
        )
        gone.start(decenza.id); runCurrent()
        assertEquals(0, core.starts)

        val offline = controller(fetcher = { _, _, _ -> error("no network") })
        offline.open(); runCurrent()
        offline.select(decenza.id)
        offline.download(); runCurrent()
        assertEquals(
            "Couldn’t download the firmware from Decenza’s GitHub (no network). Nothing was written to your DE1.",
            offline.ui.value.sourceProblem,
        )
    }

    @Test
    fun aWrongFileFor1359NamesDecenzasGitHubNotDecent() = runTest {
        val huge = controller(fetcher = { _, _, _ -> ByteArray(64) })
        huge.open(); runCurrent()
        huge.select(decenza.id)
        huge.download(); runCurrent()
        assertEquals("Decenza’s GitHub is serving a file far too large to be DE1 firmware.", huge.ui.value.sourceProblem)

        val other = FirmwareImageCheck(ok = false, byteLength = 16u, sha256 = "b", error = FirmwareImageError.NotInManifest(FirmwareImageErrorNotInManifestInner(1360u, "b")))
        assertContains(imageProblem(other, decenza.channel), "Decenza’s GitHub is serving DE1 build 1360")
        assertContains(imageProblem(other, stable.channel), "Decent is serving DE1 build 1360")
    }

    @Test
    fun aFailedOrUnverifiedDownloadNeverReachesConfirm() = runTest {
        val offline = controller(fetcher = { _, _, _ -> error("unreachable host") })
        offline.open(); runCurrent()
        offline.download(); runCurrent()
        assertEquals(FlowStep.Source, offline.ui.value.step)
        assertContains(offline.ui.value.sourceProblem ?: "", "Couldn’t download")
        assertNull(offline.ui.value.verified)

        val unpinned = controller(
            fetcher = { _, _, _ -> ByteArray(16) },
            check = FirmwareImageCheck(ok = false, byteLength = 16u, sha256 = "b", error = FirmwareImageError.NotInManifest(FirmwareImageErrorNotInManifestInner(1360u, "b"))),
        )
        unpinned.open(); runCurrent()
        unpinned.download(); runCurrent()
        assertEquals(FlowStep.Source, unpinned.ui.value.step)
        assertContains(unpinned.ui.value.sourceProblem ?: "", "build 1360")

        val bengle = controller(
            fetcher = { _, _, _ -> ByteArray(16) },
            check = FirmwareImageCheck(ok = false, byteLength = 16u, sha256 = "b", error = FirmwareImageError.BengleImage),
        )
        bengle.open(); runCurrent()
        bengle.download(); runCurrent()
        assertEquals(FlowStep.Source, bengle.ui.value.step)
        assertContains(bengle.ui.value.sourceProblem ?: "", "Bengle")
        assertNull(bengle.ui.value.verified)

        val huge = controller(fetcher = { _, _, _ -> ByteArray(64) })
        huge.open(); runCurrent()
        huge.download(); runCurrent()
        assertContains(huge.ui.value.sourceProblem ?: "", "far too large")
    }

    @Test
    fun backDuringADownloadWinsOverTheLateResult() = runTest {
        val gate = CompletableDeferred<ByteArray>()
        val c = controller(
            fetcher = { _, _, _ -> gate.await() },
            check = FirmwareImageCheck(ok = true, artifact = stable, byteLength = 16u, sha256 = "a"),
        )
        c.open(); runCurrent()
        c.download(); runCurrent()
        c.back()
        gate.complete(ByteArray(16))
        runCurrent()
        assertEquals(FlowStep.Choose, c.ui.value.step)
        assertNull(c.ui.value.sourceProblem)
    }

    /** Good firmware whose first byte says which build it is, as the core would. */
    private fun bytesOf(a: FirmwareArtifact) = ByteArray(16).also { it[0] = (a.build % 100u).toByte() }
    private val eitherIsGood: (ByteArray) -> FirmwareImageCheck = { b ->
        val which = listOf(stable, decenza).first { bytesOf(it)[0] == b[0] }
        FirmwareImageCheck(ok = true, artifact = which, byteLength = 16u, sha256 = "a")
    }

    @Test
    fun aGoodImageOfAnotherBuildIsRefusedInBothDirections() = runTest {
        for ((picked, given) in listOf(stable to decenza, decenza to stable)) {
            val c = controller(fetcher = { _, _, _ -> bytesOf(given) }, validate = eitherIsGood)
            c.open(); runCurrent()
            c.select(picked.id)
            c.download(); runCurrent()
            assertEquals(FlowStep.Source, c.ui.value.step)
            assertEquals("This file is build ${given.build}, not build ${picked.build}.", c.ui.value.sourceProblem)
            assertNull(c.ui.value.verified)
        }
    }

    /** The fetch here ignores its cancel, as a read that has just ended would. */
    @Test
    fun aDownloadLeftBehindNeverReachesTheReopenedFlow() = runTest {
        for ((first, second) in listOf(stable to decenza, decenza to stable)) {
            val core = StubCore()
            val downloads = mutableListOf<CompletableDeferred<ByteArray>>()
            val c = controller(
                core = core,
                fetcher = { _, _, onProgress ->
                    val answer = CompletableDeferred<ByteArray>().also { downloads += it }
                    withContext(NonCancellable) { answer.await() }.also { onProgress(1f) }
                },
                validate = eitherIsGood,
            )
            c.open(); runCurrent()
            c.select(first.id)
            c.download(); runCurrent()
            c.close(); runCurrent()
            downloads[0].complete(bytesOf(first)); runCurrent()
            assertEquals(FlowStep.Closed, c.ui.value.step)
            assertNull(c.ui.value.verified)

            c.open(); runCurrent()
            c.select(first.id)
            c.download(); runCurrent()
            c.close(); runCurrent()
            c.open(); runCurrent()
            c.select(second.id)
            c.download(); runCurrent()
            downloads[1].complete(bytesOf(first)); runCurrent()
            assertEquals(FlowStep.Source, c.ui.value.step)
            assertTrue(c.ui.value.downloading)
            assertEquals(0f, c.ui.value.downloadProgress)
            assertNull(c.ui.value.verified)

            downloads[2].complete(bytesOf(second)); runCurrent()
            assertEquals(FlowStep.Confirm, c.ui.value.step)
            assertEquals(second.id, c.ui.value.verified?.artifact?.id)
            c.start(second.id); runCurrent()
            assertEquals(listOf(bytesOf(second)[0] to second.id), core.started)
        }
    }

    @Test
    fun closingDropsTheVerifiedImage() = runTest {
        val core = StubCore()
        val c = controller(core = core, fetcher = { _, _, _ -> bytesOf(stable) }, validate = eitherIsGood)
        c.open(); runCurrent()
        c.download(); runCurrent()
        assertEquals(FlowStep.Confirm, c.ui.value.step)
        c.close(); runCurrent()
        c.start(stable.id); runCurrent()
        assertEquals(0, core.starts)
        assertEquals(FlowStep.Closed, c.ui.value.step)
    }

    @Test
    fun aVerifiedDownloadGoesToConfirmAndBlockersStopTheStart() = runTest {
        val core = StubCore(listOf(FlashBlocker.LowPower))
        val c = controller(
            core = core,
            fetcher = { _, _, _ -> ByteArray(16) },
            check = FirmwareImageCheck(ok = true, artifact = stable, byteLength = 16u, sha256 = "a"),
        )
        c.open(); runCurrent()
        c.download(); runCurrent()
        assertEquals(FlowStep.Confirm, c.ui.value.step)
        assertEquals(listOf<FlashBlocker>(FlashBlocker.LowPower), c.ui.value.blockers)
        c.start(stable.id); runCurrent()
        assertEquals(FlowStep.Confirm, c.ui.value.step)
        assertEquals(0, core.starts)
    }

    @Test
    fun aFlashCantStartWhileARestoreRuns() = runTest {
        val core = StubCore()
        var restoring = true
        val c = controller(
            core = core,
            fetcher = { _, _, _ -> ByteArray(16) },
            check = FirmwareImageCheck(ok = true, artifact = stable, byteLength = 16u, sha256 = "a"),
            restoreRunning = { restoring },
        )
        c.open(); runCurrent()
        c.download(); runCurrent()
        c.start(stable.id); runCurrent()
        assertEquals(FlowStep.Confirm, c.ui.value.step)
        assertEquals("A restore is running. Try again when it's done.", c.ui.value.startProblem)
        assertEquals(0, core.starts)
        restoring = false
        c.start(stable.id); runCurrent()
        assertEquals(1, core.starts)
    }

    @Test
    fun cancelAsksFirstKeepUpdatingBacksOutStopCancelsAndReleases() = runTest {
        val core = StubCore(current = status(FlashPhase.Uploading), cancelTo = status(FlashPhase.Cancelled, locks = false))
        var released = 0
        val c = controller(core = core, onRelease = { released++ })
        c.open(); runCurrent()
        assertEquals(FlowStep.Flash, c.ui.value.step)
        assertTrue(c.ui.value.running)
        c.close(); runCurrent()
        assertEquals(FlowStep.Flash, c.ui.value.step, "no closing while it runs")
        c.requestCancel()
        assertTrue(c.ui.value.confirmingCancel)
        c.keepUpdating()
        assertFalse(c.ui.value.confirmingCancel)
        assertEquals(0, core.cancels)
        c.requestCancel()
        c.confirmCancel(); runCurrent()
        assertEquals(1, core.cancels)
        assertEquals(FlashPhase.Cancelled, c.ui.value.status?.phase)
        assertEquals(1, released, "the shell hears when the flash lets go of the link")
    }

    @Test
    fun noCancelOnceVerifyStarted() = runTest {
        val c = controller(core = StubCore(current = status(FlashPhase.Verifying, canCancel = false)))
        c.open(); runCurrent()
        c.requestCancel()
        assertFalse(c.ui.value.confirmingCancel)
    }

    @Test
    fun thePowerCycleStepCannotCloseAndExitAsksFirst() = runTest {
        val markers = MemoryMarkers()
        val core = StubCore(current = status(FlashPhase.AwaitingPowerCycle, canCancel = false, canExit = true))
        val c = controller(core = core, markers = markers)
        c.open(); runCurrent()
        assertTrue(c.ui.value.holdsLink)
        assertEquals(FlashMarker(1358u, false), markers.value)
        c.close(); runCurrent()
        assertEquals(FlowStep.Flash, c.ui.value.step, "held: the modal stays up")
        assertEquals(FlashPhase.AwaitingPowerCycle, c.ui.value.status?.phase)
        c.requestExit()
        assertTrue(c.ui.value.confirmingExit)
        c.keepWaiting()
        assertFalse(c.ui.value.confirmingExit)
        assertEquals(0, core.exits)
        c.requestExit()
        c.confirmExit(); runCurrent()
        assertEquals(1, core.exits)
        assertEquals(FlowStep.Closed, c.ui.value.step)
        assertNull(markers.value)
    }

    @Test
    fun aHeldStatusWhileClosedReopensTheFlow() = runTest {
        val core = StubCore()
        val c = controller(core = core)
        c.open(); runCurrent()
        c.close(); runCurrent()
        assertEquals(FlowStep.Closed, c.ui.value.step)
        core.current = status(FlashPhase.AwaitingPowerCycle, canCancel = false, canExit = true)
        c.onLinkRestored("AA"); runCurrent()
        assertEquals(FlowStep.Flash, c.ui.value.step, "the modal comes back while the DE1 is held")
    }

    @Test
    fun thePowerCycleStepOffersConnectOrDisconnectFromTheLinkState() {
        val awaiting = status(FlashPhase.AwaitingPowerCycle)
        val foreign = awaiting.copy(foreignMachine = "BB")
        for (s in listOf(De1BleManager.State.IDLE, De1BleManager.State.DISCONNECTED)) {
            assertEquals(PowerCycleLinkAction.Connect, powerCycleLinkAction(awaiting, s), "$s")
        }
        for (s in listOf(De1BleManager.State.SCANNING, De1BleManager.State.CONNECTING)) {
            assertEquals(PowerCycleLinkAction.ConnectNow, powerCycleLinkAction(awaiting, s), "$s")
        }
        for (s in listOf(De1BleManager.State.DISCOVERING, De1BleManager.State.SUBSCRIBING)) {
            assertNull(powerCycleLinkAction(awaiting, s), "$s")
        }
        assertNull(powerCycleLinkAction(awaiting, De1BleManager.State.READY))
        assertEquals(PowerCycleLinkAction.Disconnect, powerCycleLinkAction(foreign, De1BleManager.State.READY))
        assertEquals(PowerCycleLinkAction.ConnectNow, powerCycleLinkAction(foreign, De1BleManager.State.SCANNING))
    }

    @Test
    fun machineAddressIsTheBoundDe1OrNull() = runTest {
        val awaiting = status(FlashPhase.AwaitingPowerCycle, canCancel = false, canExit = true)
        val known = controller(core = StubCore(current = awaiting), markers = MemoryMarkers(FlashMarker(1358u, false, machine = "AA:BB")))
        known.restore(); runCurrent()
        assertEquals("AA:BB", known.machineAddress)
        val blank = controller(core = StubCore(current = awaiting), markers = MemoryMarkers(FlashMarker(1358u, false, machine = "")))
        blank.restore(); runCurrent()
        assertNull(blank.machineAddress, "blank falls back to the scan")
        assertNull(controller(core = StubCore()).machineAddress)
    }

    @Test
    fun aPersistedPowerCycleMarkerIsRestoredIntoTheCore() = runTest {
        val core = StubCore(current = status(FlashPhase.AwaitingPowerCycle, canCancel = false, canExit = true))
        val c = controller(core = core, markers = MemoryMarkers(FlashMarker(1358u, true)))
        c.restore(); runCurrent()
        assertEquals(listOf(1358u to true), core.restores)
        assertTrue(c.ui.value.holdsLink)
        assertEquals(FlowStep.Flash, c.ui.value.step, "a restored lock is shown at once (audit r2 M-B)")
        assertEquals(0, core.linkRestores, "not connected yet")
    }

    @Test
    fun retryWaitsForAnInterruptedEraseToSettle() = runTest {
        val core = StubCore(current = status(FlashPhase.Failed, eraseSettling = true, locks = true))
        val c = controller(core = core)
        c.open(); runCurrent()
        c.retry(); runCurrent()
        assertEquals(FlowStep.Flash, c.ui.value.step)
        c.close(); runCurrent()
        assertEquals(FlowStep.Flash, c.ui.value.step, "no closing while the erase may still run")
        assertEquals(FlashPhase.Failed, c.ui.value.status?.phase)
    }

    @Test
    fun copyCoversFailuresBlockersCancelAndPower() {
        assertEquals(
            "The DE1 found a damaged block at 0x004800 and kept its current firmware.",
            failureText(FlashFailure.VerifyFailed(FlashFailureVerifyFailedInner(0x4800u))),
        )
        assertContains(blockerText(FlashBlocker.UnsupportedModel(coffee.crema.core.FlashBlockerUnsupportedModelInner(128u))), "Bengle")
        assertContains(cancelQuestion(1333u), "build 1333")
        assertTrue(powerOk(charging = true, levelPercent = 10))
        assertTrue(powerOk(charging = false, levelPercent = 50))
        assertFalse(powerOk(charging = false, levelPercent = 49))
        assertTrue(powerOk(charging = false, levelPercent = null))
        assertNotNull(ALPHA_POINTS.firstOrNull { "alpha" in it })
    }

    @Test
    fun aRestoreWhileAlreadyConnectedReadsTheBuildAtOnce() = runTest {
        val core = StubCore(current = status(FlashPhase.AwaitingPowerCycle, canCancel = false, canExit = true))
        val c = controller(core = core, markers = MemoryMarkers(FlashMarker(1358u, false, machine = "AA")), linkUp = { true }, machineId = { "AA" })
        c.restore(); runCurrent()
        assertEquals(1, core.linkRestores)
    }

    @Test
    fun everyLinkUpHandsTheCoreTheConnectedDe1AndNothingReleasesTheLock() = runTest {
        // The core compares machines on every link-up (audit r3 LOW-2); the
        // shell must bind the flash's DE1 and pass the connected one along.
        val core = StubCore(current = status(FlashPhase.AwaitingPowerCycle, canCancel = false, canExit = true))
        val markers = MemoryMarkers(FlashMarker(1358u, false, machine = "AA:AA", serial = 4242u))
        val c = controller(core = core, markers = markers)
        c.restore(); runCurrent()
        // The serial, plus the DE1's static address as the fallback (audit r4 LOW-1).
        assertEquals(listOf(4242u to "AA:AA"), core.bound)
        c.onLinkRestored("BB:BB"); runCurrent()
        assertEquals(listOf("BB:BB"), core.linkMachines)
        assertEquals(0, core.exits, "another DE1 never releases the lock")
        assertTrue(c.ui.value.holdsLink)
        assertNotNull(markers.value)
    }

    @Test
    fun aFlashStartedHereIsBoundToTheConnectedDe1() = runTest {
        val core = StubCore()
        val c = controller(
            core = core,
            fetcher = { _, _, _ -> ByteArray(16) },
            check = FirmwareImageCheck(ok = true, artifact = stable, byteLength = 16u, sha256 = "a"),
            machineId = { "AA:AA" },
        )
        c.open(); runCurrent()
        c.download(); runCurrent()
        core.current = status(FlashPhase.Preparing)
        c.start(stable.id); runCurrent()
        assertEquals(listOf(0u to "AA:AA"), core.bound, "the core binds the serial from the identity reads")
    }

    @Test
    fun aRestoredEraseHoldIsCappedAt60sWhateverTheWallClockSays() = runTest {
        // The clock jumped back an hour between the kill and the relaunch (audit r3 LOW-1).
        val core = StubCore(current = status(FlashPhase.Failed, eraseSettling = true, locks = true))
        controller(core = core, markers = MemoryMarkers(FlashMarker(1358u, false, eraseHoldUntil = 1_000_000L + 3_600_000L)), wall = { 1_000_000L })
            .restore(); runCurrent()
        assertEquals(listOf(1358u to 60_000L), core.holdRestores)
        // …and forward a day: expired, dropped.
        val fwd = MemoryMarkers(FlashMarker(1358u, false, eraseHoldUntil = 1_030_000L))
        val core2 = StubCore()
        controller(core = core2, markers = fwd, wall = { 1_000_000L + 86_400_000L }).restore(); runCurrent()
        assertTrue(core2.holdRestores.isEmpty())
        assertNull(fwd.value)
    }

    @Test
    fun anEraseHoldIsRestoredFromItsDeadlineAndAnExpiredOneIsDropped() = runTest {
        val core = StubCore(current = status(FlashPhase.Failed, eraseSettling = true, locks = true))
        val c = controller(core = core, markers = MemoryMarkers(FlashMarker(1358u, false, eraseHoldUntil = 1_030_000L)), wall = { 1_000_000L })
        c.restore(); runCurrent()
        assertEquals(listOf(1358u to 30_000L), core.holdRestores)
        val stale = MemoryMarkers(FlashMarker(1358u, false, eraseHoldUntil = 900_000L))
        val core2 = StubCore()
        controller(core = core2, markers = stale, wall = { 1_000_000L }).restore(); runCurrent()
        assertTrue(core2.holdRestores.isEmpty())
        assertNull(stale.value)
    }

    @Test
    fun aRestartInsideTheVerifyWindowRestoresVerifyingNotThePowerCycle() = runTest {
        // Report 06 #7: the power-cycle step told the user to switch the DE1
        // off while it may still be checking the image.
        val verifying = status(FlashPhase.Verifying, canCancel = false).copy(verifyHoldMsLeft = 90_000u)
        assertEquals(
            FlashMarker(1358u, true, verifyHoldUntil = 190_000L, machine = "AA"),
            markerFor(verifying, "AA", 100_000),
        )
        val core = StubCore(current = verifying)
        controller(core = core, markers = MemoryMarkers(FlashMarker(1358u, true, verifyHoldUntil = 1_090_000L)), wall = { 1_000_000L })
            .restore(); runCurrent()
        assertEquals(listOf(1358u to 90_000L), core.verifyRestores)
        assertTrue(core.restores.isEmpty())
        // Window over: the unconfirmed power-cycle wait, as before.
        val core2 = StubCore()
        controller(core = core2, markers = MemoryMarkers(FlashMarker(1358u, true, verifyHoldUntil = 999_000L)), wall = { 1_000_000L })
            .restore(); runCurrent()
        assertTrue(core2.verifyRestores.isEmpty())
        assertEquals(listOf(1358u to true), core2.restores)
        // A clock that jumped back can't stretch the window past 120 s.
        val core3 = StubCore(current = verifying)
        controller(core = core3, markers = MemoryMarkers(FlashMarker(1358u, true, verifyHoldUntil = 1_000_000L + 3_600_000L)), wall = { 1_000_000L })
            .restore(); runCurrent()
        assertEquals(listOf(1358u to 120_000L), core3.verifyRestores)
    }

    @Test
    fun theMarkerCoversVerifyTheEraseHoldAndThePowerCycleWait() {
        val verifying = status(FlashPhase.Verifying, canCancel = false)
        assertEquals(FlashMarker(1358u, true, machine = "AA"), markerFor(verifying, "AA", 0))
        val erasing = status(FlashPhase.Erasing).copy(eraseHoldMsLeft = 45_000u)
        assertEquals(FlashMarker(1358u, false, eraseHoldUntil = 145_000L, machine = "AA"), markerFor(erasing, "AA", 100_000))
        val awaiting = status(FlashPhase.AwaitingPowerCycle).copy(verifyUnconfirmed = true, machineSerial = 4242u)
        assertEquals(FlashMarker(1358u, true, machine = null, serial = 4242u), markerFor(awaiting, null, 0))
        assertNull(markerFor(status(FlashPhase.Uploading), "AA", 0), "the inactive bank needs no lock after a kill")
        assertNull(markerFor(status(FlashPhase.Succeeded, locks = false), "AA", 0))
        assertNull(markerFor(null, "AA", 0))
    }

    @Test
    fun theWaitingCopyFollowsTheStatus() {
        val awaiting = status(FlashPhase.AwaitingPowerCycle)
        assertContains(waitingText(awaiting.copy(machineRestarted = true, linkUp = true)), "Reading its build")
        assertContains(waitingText(awaiting.copy(machineRestarted = true)), "offline")
        assertContains(waitingText(awaiting.copy(restartedOnBuild = 1333u, verifyUnconfirmed = true)), "didn’t take")
        assertContains(waitingText(awaiting.copy(foreignMachine = "BB")), "A different DE1 is connected")
        assertContains(waitingText(awaiting.copy(machineRestarted = true, linkUp = true, identityUnknown = true)), "can’t confirm this is the DE1")
    }
}
