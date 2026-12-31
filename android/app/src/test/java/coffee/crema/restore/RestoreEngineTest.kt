package coffee.crema.restore

import android.app.Application
import coffee.crema.core.LocalState
import coffee.crema.core.PlanCode
import coffee.crema.core.ProfileMeta
import coffee.crema.core.RecipeMeta
import coffee.crema.core.RestorePlan
import coffee.crema.core.Verdict
import coffee.crema.settings.AppPrefs
import coffee.crema.settings.toCommonSettings
import coffee.crema.visualizer.DEFAULT_VISUALIZER_SYNC_PREFS
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import java.nio.file.Files
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertFailsWith
import kotlin.test.assertTrue

/**
 * The engine's steps over a sink that records them: the order, a stop at
 * every step, the marker, step 8's wait and the rules for running at all
 * (restore-safety §2 and §8, PR7a). The plan is the real core's.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RestoreEngineTest {
    private val json = Json { ignoreUnknownKeys = true; coerceInputValues = true; encodeDefaults = true }
    private val dir = Files.createTempDirectory("restore-engine").toFile()
    private val marker = RestoreMarkerStore(File(dir, RestoreMarkerStore.FILE_NAME), json)

    @After fun reset() = RestoreEngine.resetForTest()

    /** A device with [beans] and [shots], as the plan reads it. */
    private fun local(beans: List<String> = listOf("b1"), shots: List<String> = emptyList(), busy: Boolean = false) = LocalState(
        shell = "android",
        historyCapacity = 300u,
        machineBusy = busy,
        health = emptyList(),
        beans = beans,
        deletedBeans = emptyList(),
        roasters = emptyList(),
        deletedRoasters = emptyList(),
        grinders = emptyList(),
        profiles = emptyList(),
        recipes = emptyList(),
        customMethods = emptyList(),
        shots = shots.map { coffee.crema.core.LocalShot(it, hasSamples = true) },
        photos = emptyList(),
        beansMissingPhoto = emptyList(),
        profileMeta = ProfileMeta(emptyList(), emptyList()),
        recipeMeta = RecipeMeta(HashMap(), emptyList(), HashMap()),
        common = AppPrefs().toCommonSettings(),
        visualizerPrefs = DEFAULT_VISUALIZER_SYNC_PREFS,
        totalLitres = 5.0,
        addedBeans = emptyList(),
        deletedShots = emptyList(),
        deletedShotsUnavailable = false,
        recipeRunOpen = false,
    )

    /** The core's Android backup fixture: a bean, a roaster, a shot, a profile, settings. */
    private val backup = File("../../core/de1-domain/tests/fixtures/backup/android-backup.crema.jsonl").readBytes()
    private val BEAN = "bean:android-1"

    private class FakeSink(var state: LocalState) : RestoreSink {
        val calls = mutableListOf<String>()
        var busy = false
        var deleted: MarkerDeletes? = null
        var deletesOk = true
        var paused = 0
        val pausedAt = mutableListOf<String>()
        var beforeLibrary: suspend () -> Unit = {}
        var ledgerOk = true
        var singletonResult = SingletonRestoreResult(true)
        var backup: String? = null
        var restoreStarted = false
        override fun backupRunning() = backup
        override suspend fun restoreStarts() { restoreStarted = true }
        override suspend fun localState() = state
        override fun machineBusy() = busy
        override suspend fun cancelTombstones(ids: List<String>) = true.also { calls += "tombstones" }
        override suspend fun putPhotos(plan: RestorePlan, staged: Map<String, File>) = true.also { calls += "photos" }
        override suspend fun applyRecipes(plan: RestorePlan, records: RestoreRecords) = true.also { calls += "recipes" }
        override suspend fun applyLibrary(plan: RestorePlan, records: RestoreRecords): Boolean {
            beforeLibrary()
            calls += "beans"
            return true
        }
        override suspend fun applyProfiles(plan: RestorePlan, records: RestoreRecords) = true.also { calls += "profiles" }
        var shotsRefusal: String? = null
        var shotsRefused: String? = null
        override suspend fun shotsRefusal(plan: RestorePlan, records: RestoreRecords) = shotsRefusal
        override suspend fun applyShots(plan: RestorePlan, records: RestoreRecords): Int? = 0.also {
            calls += "shots"
            if (paused > 0) pausedAt += "shots"
            shotsRefused?.let { throw RestoreRefusal(it) }
        }
        override suspend fun applyDeletedShots(plan: RestorePlan, records: RestoreRecords) = ledgerOk.also { calls += "ledger" }
        override suspend fun applySingletons(plan: RestorePlan, records: RestoreRecords) = singletonResult.also { calls += "settings" }
        override suspend fun runDeletes(deletes: MarkerDeletes): Boolean {
            deleted = deletes
            calls += "deletes"
            return deletesOk
        }
        override fun pauseDeletes() { paused++ }
        override fun resumeDeletes() { paused-- }
        override fun changedDirs(): List<File> = emptyList()
    }

    private fun prepared() = prepareBackup(backup, "test", File(dir, "stage"))
    private fun records(p: PreparedBackup) = RestoreRecords.read(p, json, 0L)

    private fun engine(sink: FakeSink, waitMs: Long = 200) =
        RestoreEngine(sink, marker, json, machineWaitMs = waitMs)

    /** #488 review SF1: a roaster tombstone in the backup is restored, but a report doesn't count it. */
    @Test
    fun aRestoreReportLeavesRoasterTombstonesOutOfItsCounts() {
        val text = backup.decodeToString()
        val tomb = """{"canonicalRoasterId":null,"catalogueRoasterId":null,"city":null,"country":null,"createdAt":1790000000000,""" +
            """"deletedAt":1790000000001,"id":"roaster:gone","imageUrl":null,"kind":"roaster","metadata":{},"name":"Sey","notes":"",""" +
            """"updatedAt":1790000000000,"visualizerId":"vz-r","website":null}"""
        val withTomb = text.replace("\"roasterCount\":1", "\"roasterCount\":2").trimEnd('\n') + "\n" + tomb + "\n"
        val p = prepareBackup(withTomb.toByteArray(), "test", File(dir, "stage"))
        val plan = planFor(p, RestoreKind.MERGE, local(beans = emptyList()), json)
        assertTrue("roaster:gone" in plan.roasters.add, "the tombstone is restored: ${plan.roasters}")
        val (_, body) = confirmText(plan)
        assertTrue("1 roaster" in body && "2 roasters" !in body, body)
    }

    @Test
    fun aMergeRunsEveryStepInOrderThenClearsItsMarker() = runBlocking<Unit> {
        val sink = FakeSink(local(beans = listOf(BEAN)))
        val e = engine(sink)
        val p = prepared()
        val plan = e.plan(p, RestoreKind.MERGE)
        val out = e.run(p, RestoreKind.MERGE, records(p), expected = plan)
        assertIs<RestoreOutcome.Done>(out)
        assertEquals(listOf("tombstones", "photos", "recipes", "beans", "profiles", "shots", "ledger", "deletes"), sink.calls.filter { it != "settings" })
        assertNull(marker.read(), "a finished restore leaves no marker")
        assertEquals(RestoreState.IDLE, e.state())
    }

    /** #956 review: the deleted-shots ledger is best-effort, as every ledger
     *  write is; one that fails warns and the restore goes on. */
    @Test
    fun aLedgerWriteThatFailsWarnsAndTheRestoreGoesOn() = runBlocking<Unit> {
        val sink = FakeSink(local(beans = listOf(BEAN))).apply { ledgerOk = false }
        val e = engine(sink)
        val p = prepared()
        val out = assertIs<RestoreOutcome.Done>(e.run(p, RestoreKind.MERGE, records(p), expected = e.plan(p, RestoreKind.MERGE)))
        assertTrue(out.ledgerFailed)
        assertTrue("deletes" in sink.calls, "${sink.calls}")
        assertNull(marker.read())
        assertTrue("The deleted-shots list wasn't fully restored." in outcomeMessage(out), outcomeMessage(out))
    }

    /** #1013: a ledger that couldn't be read can't keep deleted shots out, so
     *  Merge is refused, in words; Replace still runs. */
    @Test
    fun aMergeIsRefusedWhileTheDeletedShotsLedgerCantBeRead() = runBlocking<Unit> {
        val sink = FakeSink(local(beans = listOf(BEAN)).copy(deletedShotsUnavailable = true))
        val e = engine(sink)
        val p = prepared()
        for (revive in listOf(false, true)) {
            val plan = e.plan(p, RestoreKind.MERGE, reviveDeleted = revive)
            assertEquals(coffee.crema.core.Verdict.Refused, plan.verdict)
            assertEquals(coffee.crema.core.PlanCode.DeletedShotsUnavailable, plan.refusals.first().code)
            assertEquals(
                "Couldn't read the list of shots deleted on this device, so Merge could bring them back. Nothing was changed. Replace still works.",
                refusalMessage(plan),
            )
        }
        val replace = planFor(p, RestoreKind.REPLACE, sink.state, json)
        assertTrue(replace.refusals.none { it.code == coffee.crema.core.PlanCode.DeletedShotsUnavailable }, "${replace.refusals}")
        assertEquals(listOf("shot:android-1"), replace.shots.add)
    }

    /** #956: Merge leaves out a shot deleted here whose row is gone, known by
     *  the deleted-shots ledger's entry for its id (#1013), in Beans import's
     *  words; Replace restores it. */
    @Test
    fun aMergeLeavesOutAShotOnTheDeletedShotsLedgerAndSaysSo() = runBlocking<Unit> {
        // The fixture's shot, by its id; and the same second on another shot's
        // entry, which mustn't leave it out.
        val gone = coffee.crema.core.DeletedShot(
            completedAt = 1_790_000_000_000, beanName = "halo hambela", deletedAt = 1_790_000_500_000, shotId = "shot:android-1",
        )
        val other = coffee.crema.core.DeletedShot(
            completedAt = 1_790_000_000_400, beanName = "halo hambela", deletedAt = 1_790_000_500_000, shotId = "shot:android-9",
        )
        assertEquals(
            listOf("shot:android-1"),
            engine(FakeSink(local(beans = listOf(BEAN)).copy(deletedShots = listOf(other)))).plan(prepared(), RestoreKind.MERGE).shots.add,
        )
        val sink = FakeSink(local(beans = listOf(BEAN)).copy(deletedShots = listOf(gone)))
        val e = engine(sink)
        val p = prepared()
        val plan = e.plan(p, RestoreKind.MERGE)
        assertEquals(listOf("shot:android-1"), plan.shots.deletedLeftOut)
        assertTrue(plan.shots.add.isEmpty(), "${plan.shots}")
        assertTrue("1 deleted shot left out." in confirmText(plan).second, confirmText(plan).second)
        val out = assertIs<RestoreOutcome.Done>(e.run(p, RestoreKind.MERGE, records(p), expected = plan))
        assertTrue("1 deleted shot left out." in outcomeMessage(out), outcomeMessage(out))
        // Bringing back deleted shots is for tombstones; the ledger's stay out.
        assertEquals(listOf("shot:android-1"), e.plan(p, RestoreKind.MERGE, reviveDeleted = true).shots.deletedLeftOut)
        // Replace makes the device the backup.
        val replace = planFor(p, RestoreKind.REPLACE, sink.state, json)
        assertEquals(listOf("shot:android-1"), replace.shots.add)
        assertTrue(replace.shots.deletedLeftOut.isEmpty())
    }

    @Test
    fun aDeclinedFlowMergeFinishesTheRestoreButReportsTheKeptCalibration() = runBlocking<Unit> {
        val withLedger = backup.decodeToString().trimEnd('\n') + "\n" +
            """{"kind":"flowCalibration","machines":{}}""" + "\n"
        val p = prepareBackup(withLedger.toByteArray(), "test", File(dir, "stage"))
        val kept = "Flow calibration wasn’t merged. Your device kept its calibration. Try Merge again."
        for (result in listOf(SingletonRestoreResult(true, true), SingletonRestoreResult(true), SingletonRestoreResult(false))) {
            marker.clear()
            val sink = FakeSink(local(beans = emptyList()).copy(flowCalibrationRows = 1u)).apply { singletonResult = result }
            val e = engine(sink)
            val plan = e.plan(p, RestoreKind.MERGE)
            assertEquals(true, plan.flowCalibrationMerge)
            val out = e.run(p, RestoreKind.MERGE, records(p), expected = plan)
            if (result.stored) {
                assertIs<RestoreOutcome.Done>(out)
                assertEquals(result.flowCalibrationKept, out.flowCalibrationKept)
                assertEquals(result.flowCalibrationKept, kept in outcomeMessage(out))
                assertTrue("shots" in sink.calls && "deletes" in sink.calls, "${sink.calls}")
                assertNull(marker.read())
            } else {
                assertIs<RestoreOutcome.Stopped>(out)
                assertEquals(RestoreStep.SETTINGS, out.at)
                assertTrue(kept !in outcomeMessage(out))
                assertEquals(RestoreMarkerStore.PHASE_APPLYING, marker.read()?.phase)
            }
        }
    }

    /** #1262: shots step 7 can't write stop the run before step 1, and the message says why, not storage. */
    @Test
    fun shotsTheStoreCantTakeStopTheRunBeforeAnythingChanges() = runBlocking<Unit> {
        val sink = FakeSink(local(beans = emptyList())).apply { shotsRefusal = "a recipe shot is still being saved" }
        val e = engine(sink)
        val p = prepared()
        val out = assertIs<RestoreOutcome.Stopped>(e.run(p, RestoreKind.REPLACE, records(p), expected = e.plan(p, RestoreKind.REPLACE)))
        assertEquals(emptyList(), sink.calls, "no step ran")
        assertEquals(emptyList(), out.landed)
        assertNull(marker.read(), "no marker: nothing to finish")
        assertEquals("Restore stopped at shots: a recipe shot is still being saved. Nothing was changed.", outcomeMessage(out))
    }

    /** #1262: a step that refuses for a reason says it, with what landed, and doesn't blame storage. */
    @Test
    fun aStepThatRefusesSaysWhy() = runBlocking<Unit> {
        val sink = FakeSink(local(beans = emptyList())).apply { shotsRefused = "the backup's copy of a recipe shot can't be read here (shot:x)" }
        val e = engine(sink)
        val p = prepared()
        val out = assertIs<RestoreOutcome.Stopped>(e.run(p, RestoreKind.REPLACE, records(p), expected = e.plan(p, RestoreKind.REPLACE)))
        assertEquals(RestoreStep.SHOTS, out.at)
        val text = outcomeMessage(out)
        assertTrue(text.startsWith("Restore stopped at shots: the backup's copy of a recipe shot can't be read here (shot:x)."), text)
        assertTrue("storage" !in text, text)
    }

    @Test
    fun aStopAtAnyStepKeepsTheMarkerAndARerunFinishes() = runBlocking<Unit> {
        for (step in RestoreStep.entries) {
            marker.clear()
            val sink = FakeSink(local(beans = emptyList()))
            val e = engine(sink)
            val p = prepared()
            val plan = e.plan(p, RestoreKind.REPLACE)
            e.failAt = step
            val out = e.run(p, RestoreKind.REPLACE, records(p), expected = plan)
            assertIs<RestoreOutcome.Stopped>(out, "$step")
            assertEquals(step, out.at)
            assertEquals(RestoreStep.entries.takeWhile { it != step }.filter { it != RestoreStep.SETTINGS || step == RestoreStep.SETTINGS }, out.landed, "$step")
            if (step != RestoreStep.MARKER) {
                assertEquals(RestoreMarkerStore.PHASE_APPLYING, marker.read()?.phase, "$step")
                assertEquals(RestoreState.LEFTOVER, e.state(), "$step")
            }
            assertTrue("deletes" !in sink.calls, "no delete ran at $step")
            e.failAt = null
            assertIs<RestoreOutcome.Done>(e.run(p, RestoreKind.REPLACE, records(p), expected = e.plan(p, RestoreKind.REPLACE)), "re-run after $step")
            assertNull(marker.read())
        }
    }

    /** #680: a backup that started after the report's check but before the run
     *  holds the engine is seen once it does: a Replace waits, a Merge runs. */
    @Test
    fun aReplaceWaitsForABackupStillBeingBuilt() = runBlocking<Unit> {
        val sink = FakeSink(local()).apply { backup = "a backup is being made" }
        val e = engine(sink)
        val p = prepared()
        val out = e.run(p, RestoreKind.REPLACE, records(p), expected = e.plan(p, RestoreKind.REPLACE))
        assertEquals(RestoreOutcome.BackupRunning("a backup is being made"), out)
        assertEquals("Replace waits while a backup is being made.", outcomeMessage(out))
        assertEquals(emptyList(), sink.calls)
        assertTrue(!sink.restoreStarted, "nothing ran")
        assertNull(marker.read())
        assertEquals(RestoreState.IDLE, e.state())
        // A Merge wipes nothing: it runs.
        val merge = FakeSink(local(beans = listOf(BEAN))).apply { backup = "a backup is being made" }
        val m = engine(merge)
        assertIs<RestoreOutcome.Done>(m.run(p, RestoreKind.MERGE, records(p), expected = m.plan(p, RestoreKind.MERGE)))
    }

    /** #680: the "Back up first" label is the core's, as web's. */
    @Test
    fun backUpFirstSaysWhereItGoes() {
        assertEquals("To Drive", backUpFirstLabel(coffee.crema.core.BackupDestination.Drive))
        assertEquals("To a file", backUpFirstLabel(coffee.crema.core.BackupDestination.File))
    }

    @Test
    fun aPlanThatNeedsAYesDoesNothingWithoutOne() = runBlocking<Unit> {
        val sink = FakeSink(local())
        val e = engine(sink)
        val p = prepared()
        val out = e.run(p, RestoreKind.REPLACE, records(p))
        assertIs<RestoreOutcome.Unconfirmed>(out)
        assertEquals(emptyList(), sink.calls)
        assertNull(marker.read())
    }

    @Test
    fun aDeviceThatChangedRunsNothing() = runBlocking<Unit> {
        val sink = FakeSink(local(beans = emptyList()))
        val e = engine(sink)
        val p = prepared()
        val seen = e.plan(p, RestoreKind.MERGE)
        sink.state = local(beans = listOf(BEAN))
        assertIs<RestoreOutcome.Changed>(e.run(p, RestoreKind.MERGE, records(p), expected = seen))
        assertEquals(emptyList(), sink.calls)
    }

    @Test
    fun aShotOrAFlashRefusesAtStepZero() = runBlocking<Unit> {
        val sink = FakeSink(local()).apply { busy = true }
        val e = engine(sink)
        val p = prepared()
        val out = e.run(p, RestoreKind.MERGE, records(p), expected = e.plan(p, RestoreKind.MERGE))
        assertIs<RestoreOutcome.Refused>(out)
        assertEquals(PlanCode.MachineBusy, out.plan.refusals.first().code)
        assertEquals(emptyList(), sink.calls)
    }

    @Test
    fun aShotThatOutlastsStepEightSkipsSettingsAndSaysSo() = runBlocking<Unit> {
        val sink = FakeSink(local(beans = emptyList()))
        sink.beforeLibrary = { sink.busy = true }
        val e = engine(sink, waitMs = 50)
        val p = prepared()
        val plan = e.plan(p, RestoreKind.REPLACE)
        val out = e.run(p, RestoreKind.REPLACE, records(p), expected = plan)
        assertIs<RestoreOutcome.Done>(out)
        assertTrue(out.singletonsSkipped)
        assertTrue("settings" !in sink.calls)
        assertTrue("settings and maintenance weren't changed" in outcomeMessage(out))
    }

    @Test
    fun oneRestoreAtATime() = runBlocking<Unit> {
        val sink = FakeSink(local(beans = listOf(BEAN)))
        val gate = CompletableDeferred<Unit>()
        sink.beforeLibrary = { gate.await() }
        val e = engine(sink)
        val p = prepared()
        val plan = e.plan(p, RestoreKind.MERGE)
        val first = async { e.run(p, RestoreKind.MERGE, records(p), expected = plan) }
        while (e.state() != RestoreState.RUNNING) kotlinx.coroutines.yield()
        // A second one, bounded from outside its NonCancellable run: without the
        // rule it would wait on the same gate, and this fails rather than hangs.
        val second = async { e.run(p, RestoreKind.MERGE, records(p), expected = plan) }
        val got = kotlinx.coroutines.withTimeoutOrNull(5_000) { second.await() }
        gate.complete(Unit)
        assertEquals(RestoreOutcome.Busy, got)
        assertIs<RestoreOutcome.Done>(first.await())
    }

    @Test
    fun theMarkerKeepsEarlierDeletesAndBootRunsAFinishedOnesDeletes() = runBlocking<Unit> {
        assertTrue(marker.begin(RestoreKind.REPLACE, "Pixel", MarkerDeletes(shots = listOf("a")), 1))
        assertTrue(marker.begin(RestoreKind.REPLACE, "Pixel", MarkerDeletes(shots = listOf("b"), photos = listOf("p")), 2))
        assertEquals(MarkerDeletes(listOf("a", "b"), listOf("p")), marker.read()?.deletes)
        val sink = FakeSink(local())
        val e = engine(sink)
        assertEquals("Pixel", e.checkAtBoot(), "an applying marker is an interrupted restore")
        assertNull(sink.deleted)
        e.dismissLeftover()
        assertEquals(MarkerDeletes(listOf("a", "b"), listOf("p")), sink.deleted)
        assertNull(marker.read())
    }

    @Test
    fun aRerunAfterTheBeansLandedKeepsItsShotsDebit() = runBlocking<Unit> {
        // Merge onto a device without the backup's bean: the shot on it is no zeroDebit.
        val sink = FakeSink(local(beans = emptyList()))
        val e = engine(sink)
        val p = prepared()
        val clean = e.plan(p, RestoreKind.MERGE)
        assertEquals(listOf(BEAN), clean.beans.add)
        assertEquals(emptyList(), clean.shots.zeroDebit)
        e.failAt = RestoreStep.PROFILES
        assertIs<RestoreOutcome.Stopped>(e.run(p, RestoreKind.MERGE, records(p), expected = clean))
        assertEquals(listOf(BEAN), marker.read()?.addedBeans)
        // The bean landed before the stop: the re-run's plan reads it as the restore's own.
        sink.state = local(beans = listOf(BEAN))
        val rerun = e.plan(p, RestoreKind.MERGE)
        assertEquals(emptyList(), rerun.shots.zeroDebit, "the bag a stopped run added isn't the device's own")
    }

    @Test
    fun theSaveDiffDeletesNothingFromStepOneAndResumesHoweverItEnds() = runBlocking<Unit> {
        for (stop in listOf(null, RestoreStep.SHOTS, RestoreStep.SETTINGS)) {
            marker.clear()
            val sink = FakeSink(local(beans = emptyList()))
            val e = engine(sink)
            val p = prepared()
            e.failAt = stop
            e.run(p, RestoreKind.REPLACE, records(p), expected = e.plan(p, RestoreKind.REPLACE))
            if (stop != RestoreStep.SHOTS) assertEquals(listOf("shots"), sink.pausedAt, "$stop")
            assertEquals(0, sink.paused, "resumed after $stop")
        }
    }

    @Test
    fun aFinishingMarkerWhoseDeletesWaitedIsKept() = runBlocking<Unit> {
        assertTrue(marker.begin(RestoreKind.REPLACE, "Pixel", MarkerDeletes(shots = listOf("a")), 1))
        assertTrue(marker.finishing())
        val sink = FakeSink(local()).apply { deletesOk = false }
        val e = engine(sink)
        assertNull(e.checkAtBoot())
        assertEquals(RestoreMarkerStore.PHASE_FINISHING, marker.read()?.phase, "the deletes are still owed")
        sink.deletesOk = true
        e.checkAtBoot()
        assertNull(marker.read())
    }

    @Test
    fun addedBeansCountOnlyForARerunOfTheSameBackup() = runBlocking<Unit> {
        // Restore A stops after its beans landed.
        val sink = FakeSink(local(beans = emptyList()))
        val e = engine(sink)
        val a = prepared()
        e.failAt = RestoreStep.PROFILES
        assertIs<RestoreOutcome.Stopped>(e.run(a, RestoreKind.MERGE, records(a), expected = e.plan(a, RestoreKind.MERGE)))
        sink.state = local(beans = listOf(BEAN))
        // Backup B, made at another time, holding the same bean: for B the bag is this device's.
        val b = prepareBackup(madeAt(42), "another backup", File(dir, "stage-b"))
        val forB = e.plan(b, RestoreKind.MERGE)
        assertTrue(forB.shots.zeroDebit.isNotEmpty(), "A's marker says nothing about B")
        // B's own marker then carries none of A's beans.
        e.failAt = RestoreStep.PROFILES
        e.run(b, RestoreKind.MERGE, records(b), expected = forB)
        assertEquals(emptyList(), marker.read()?.addedBeans)
        assertEquals("another backup", marker.read()?.backupName)
    }

    /** The fixture with its header's `createdAt` set to [at]: another backup. */
    private fun madeAt(at: Long): ByteArray =
        String(backup).replaceFirst("\"createdAt\":1790000000000", "\"createdAt\":$at").toByteArray().also {
            assertTrue(!it.contentEquals(backup))
        }

    @Test
    fun aRestoreOfAFromAFileCutOffThenRunAgainFromDriveKeepsItsDebits() = runBlocking<Unit> {
        // DECISIONS §7: the same backup by its header, whatever the file is called.
        val sink = FakeSink(local(beans = emptyList()))
        val e = engine(sink)
        val fromFile = prepareBackup(backup, "crema-backup.crema.zip", File(dir, "stage-file"))
        e.failAt = RestoreStep.PROFILES
        assertIs<RestoreOutcome.Stopped>(e.run(fromFile, RestoreKind.MERGE, records(fromFile), expected = e.plan(fromFile, RestoreKind.MERGE)))
        assertEquals(listOf(BEAN), marker.read()?.addedBeans)
        sink.state = local(beans = listOf(BEAN))
        // The same bytes from Drive, under Drive's file name.
        val fromDrive = prepareBackup(backup, "crema-backup-tablet-20261108-0800.crema.zip", File(dir, "stage-drive"))
        assertEquals(fromFile.identity, fromDrive.identity)
        val again = e.plan(fromDrive, RestoreKind.MERGE)
        assertEquals(emptyList(), again.shots.zeroDebit, "the bag the file's run added isn't the device's own")
        e.failAt = null
        assertIs<RestoreOutcome.Done>(e.run(fromDrive, RestoreKind.MERGE, records(fromDrive), expected = again))
        assertNull(marker.read())
    }

    @Test
    fun aBackupIsIdentifiedByItsHeaderAndByItsFileNameOnlyWithoutOne() {
        val a = prepareBackup(backup, "one name", File(dir, "s1"))
        assertEquals("""[1790000000000,"Android fixture","fixture"]""", a.identity)
        assertEquals(a.identity, prepareBackup(backup, "another name", File(dir, "s2")).identity)
        assertTrue(a.identity != prepareBackup(madeAt(42), "one name", File(dir, "s3")).identity)
        val headless = ("{ not a header\n" + String(backup).substringAfter('\n')).toByteArray()
        assertEquals("""["file","x.zip"]""", prepareBackup(headless, "x.zip", File(dir, "s4")).identity)
        assertTrue(prepareBackup(headless, "x.zip", File(dir, "s5")).identity != prepareBackup(headless, "y.zip", File(dir, "s6")).identity)
    }

    @Test
    fun aRefusedBackupChangesNothing() = runBlocking<Unit> {
        val sink = FakeSink(local(beans = listOf(BEAN, "b9")))
        val e = engine(sink)
        val damaged = prepareBackup((String(backup) + "\n{ not json").toByteArray(), "bad", File(dir, "stage"))
        val plan = e.plan(damaged, RestoreKind.REPLACE)
        assertEquals(Verdict.Refused, plan.verdict)
        assertTrue("This backup is damaged" in refusalMessage(plan), refusalMessage(plan))
        assertIs<RestoreOutcome.Refused>(e.run(damaged, RestoreKind.REPLACE, records(damaged), expected = plan))
        assertEquals(emptyList(), sink.calls)
    }

    /** What a restore keeps is capped, so a backup can't make it hold without bound (security review of #395). */
    @Test
    fun `records past the restore's budget refuse the read before any write`() {
        val p = prepared()
        val whole = RestoreRecords.read(p, json, 0L)
        assertTrue(whole.parsed.beans.isNotEmpty(), "under the budget, the backup reads")
        assertFailsWith<coffee.crema.persist.ImportTooLargeException> {
            RestoreRecords.read(p, json, 0L, maxKeptBytes = 64)
        }
    }

    /** The cap follows the heap, so it can trip before the parse runs out of memory (REVIEW-395). */
    @Test
    fun `the kept-records cap is an eighth of the heap, with a floor`() {
        assertEquals(64L * 1024 * 1024, RestoreRecords.defaultMaxKeptBytes(512L * 1024 * 1024))
        assertEquals(RestoreRecords.MIN_KEPT_BYTES, RestoreRecords.defaultMaxKeptBytes(128L * 1024 * 1024))
        // A 256 MB heap ran out of memory at 46 MB kept: its cap must stay well under that.
        assertTrue(RestoreRecords.defaultMaxKeptBytes(256L * 1024 * 1024) <= 32L * 1024 * 1024)
        // The default, on this heap, stays well below what 7x would exhaust.
        assertTrue(RestoreRecords.defaultMaxKeptBytes() * 7 <= Runtime.getRuntime().maxMemory() || RestoreRecords.defaultMaxKeptBytes() == RestoreRecords.MIN_KEPT_BYTES)
    }
}
