package coffee.crema.ui

import android.app.Application
import android.os.SystemClock
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.NotificationSource
import coffee.crema.core.RunActionKind
import coffee.crema.core.ShotDisposition
import coffee.crema.history.Stage2Rule
import coffee.crema.history.isNativeRow
import coffee.crema.persist.SafeFile
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/**
 * A Replace over rows the core wrote in its own shape: a recipe's captured
 * shot, from a real run on the stage-2 boot, through the real backup and
 * history.db.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class ReplaceCoreRowsVmTest {
    @get:Rule val stage2 = Stage2Rule(enabled = true)
    private val viewModels = ViewModelStore()

    @Before fun open() = SafeFile.openAllForTest()

    @After fun close() {
        AppBoot.enabledForTest = null
        VmHarness.end(viewModels)
    }

    private val shotStep =
        """{"id":"s_shot0000","kind":"shot","profile":{"type":"profile","id":"profile:example","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}}"""
    private val shotDoc =
        """{"v":1,"id":"recipe:example-shot","name":"Example shot","steps":[$shotStep,${shotStep.replace("s_shot0000", "s_shot0001")}],"createdAt":1,"updatedAt":1}"""

    private fun captureOf(raw: String): UInt? = Json.parseToJsonElement(raw).jsonObject.getValue("events").jsonArray
        .single { it.jsonObject.getValue("type").jsonPrimitive.content == "ShotCompleted" }
        .jsonObject.getValue("content").jsonObject["recipe_capture"]
        ?.takeUnless { it == JsonNull }?.jsonPrimitive?.content?.toUInt()

    private fun session(): MainViewModel {
        VmHarness.boot = AppBootKind.Recipes
        val vm = VmHarness.build(viewModels)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the boot") { VmHarness.library(vm).recipeRouteReadyNow }
        VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), 0uL)
        return vm
    }

    /** A recipe's shot pulled on the machine and captured, its run then ended: the row's id. */
    private fun recipeShot(vm: MainViewModel): String {
        val core = VmHarness.bridge(vm)
        val t0 = SystemClock.elapsedRealtime().toULong()
        core.setWallClock(t0, System.currentTimeMillis().toULong())
        val held = VmHarness.ownState(vm).profiles.first().id
        vm.recipeRun.recipeDocJson = { id -> shotDoc.replace("profile:example", held).takeIf { id == "recipe:example-shot" } }
        assertTrue(VmHarness.onMain("arm") { vm.recipeRun.arm("recipe:example-shot") })
        assertTrue(VmHarness.onMain("start") { vm.recipeRun.act(RunActionKind.Start) })
        VmHarness.idleUntil("the core's shot start ran") { vm.live.value.eventLog.any { "weight stop is off for this shot" in it } }
        core.setCupDoseReading(18f, t0 + 1uL, System.currentTimeMillis().toULong())
        val at = SystemClock.elapsedRealtime().toULong() + 10uL
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), at)
        core.onNotification(NotificationSource.DE1_SHOT_SAMPLE,
            byteArrayOf(0x12, 0x34, 0x90.toByte(), 0, 0x28, 0, 0x5c, 0x80.toByte(), 0, 0x58, 0, 0x5a, 0, 0x5d, 0, 0x60, 0x40, 3, 0x96.toByte()), at + 250uL)
        val done = core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), at + 12_000uL)
        val library = VmHarness.library(vm)
        library.captureCompletedShot(12_000L, 0f, null, null,
            now = System.currentTimeMillis(), shotId = "shot:example", disposition = ShotDisposition.Record, sampleCount = 1u,
            recipeCapture = assertNotNull(captureOf(done)))
        VmHarness.advance(12_100)
        VmHarness.idleUntil("the capture landed") {
            library.recipeDrainIdleForTest && library.recipeWorkForTest?.isCompleted != false && VmHarness.rows(vm).any { it.run != null }
        }
        vm.recipeRun.refresh()
        assertTrue(VmHarness.onMain("end") { vm.recipeRun.act(RunActionKind.End) }, "the run ends")
        val ended = VmHarness.ownState(vm).recipeRun.view
        assertTrue(ended == null || !runLive(ended), "ended: ${ended?.phase}")
        // The cup's checkpoint closes it in history, as the app's does.
        VmHarness.onMain("the cup's checkpoint") { library.recipeCheckpoint(60_000, System.currentTimeMillis()) }
        // The end and the checkpoint are written afterwards (X66).
        VmHarness.idleUntil("written") { library.recipeInputSettled }
        return VmHarness.rows(vm).first { it.run != null }.id
    }

    private fun raw(vm: MainViewModel, id: String) = assertNotNull(VmHarness.library(vm).historyStoreForTest.truthRowJsonForTest(id), "the row is there")

    /** The row's note, and that history.db still holds it in the core's shape with its curve inline. */
    private fun coreNote(vm: MainViewModel, id: String): String? {
        val row = Json.parseToJsonElement(raw(vm, id)).jsonObject
        assertTrue(isNativeRow(row), "still in the core's shape")
        assertEquals(1, row.getValue("record").jsonObject.getValue("samples").jsonArray.size, "its curve inline")
        return row.getValue("metadata").jsonObject["notes"]?.jsonPrimitive?.content
    }

    @Test fun `Replace brings back the backup's note on a recipe's captured shot`() {
        val vm = session()
        val id = recipeShot(vm)
        val library = VmHarness.library(vm)
        fun write(text: String) {
            VmHarness.onMain("note") { library.updateShot(id, 0, text) }
            VmHarness.idleUntil("the note") { library.findShot(id)!!.notes.orEmpty() == text && coreNote(vm, id).orEmpty() == text }
        }
        write("In the backup")
        val backup = assertNotNull(VmHarness.backupBytes(vm))
        write("Changed here")

        VmHarness.restore(vm, backup, MainViewModel.RestoreMode.WIPE)
        assertEquals("In the backup", coreNote(vm, id))
        assertEquals("In the backup", library.findShot(id)!!.notes)
        assertEquals(1, VmHarness.whole(vm, id).samples.size, "the shot opens with its curve")
    }

    /** A shot pulled on the recipe boot with no recipe is in the core's shape too. */
    private fun plainShot(vm: MainViewModel): String {
        val core = VmHarness.bridge(vm)
        val t0 = SystemClock.elapsedRealtime().toULong()
        core.setWallClock(t0, System.currentTimeMillis().toULong())
        val at = t0 + 10uL
        core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(4, 5), at)
        core.onNotification(NotificationSource.DE1_SHOT_SAMPLE,
            byteArrayOf(0x12, 0x34, 0x90.toByte(), 0, 0x28, 0, 0x5c, 0x80.toByte(), 0, 0x58, 0, 0x5a, 0, 0x5d, 0, 0x60, 0x40, 3, 0x96.toByte()), at + 250uL)
        val done = core.onNotification(NotificationSource.DE1_STATE, byteArrayOf(2, 0), at + 12_000uL)
        val library = VmHarness.library(vm)
        library.captureCompletedShot(12_000L, 0f, null, null,
            now = System.currentTimeMillis(), shotId = "shot:plain", disposition = ShotDisposition.Record, sampleCount = 1u,
            recipeCapture = captureOf(done))
        VmHarness.advance(12_100)
        VmHarness.idleUntil("the shot landed") { library.recipeDrainIdleForTest && VmHarness.rows(vm).isNotEmpty() }
        return VmHarness.rows(vm).single().id
    }

    @Test fun `a Replace with nothing changed finishes over a plain shot from the recipe boot`() {
        val vm = session()
        val id = plainShot(vm)
        VmHarness.library(vm).let { l -> VmHarness.onMain("note") { l.updateShot(id, 0, "Kept") } }
        VmHarness.idleUntil("the note") { coreNote(vm, id) == "Kept" }
        val backup = assertNotNull(VmHarness.backupBytes(vm))
        VmHarness.restore(vm, backup, MainViewModel.RestoreMode.WIPE)
        assertEquals("Kept", coreNote(vm, id))
    }

    @Test fun `a Merge with nothing changed finishes over a recipe's shot`() {
        val vm = session()
        val id = recipeShot(vm)
        val backup = assertNotNull(VmHarness.backupBytes(vm))
        VmHarness.restore(vm, backup, MainViewModel.RestoreMode.MERGE)
        coreNote(vm, id)
    }

    /** [zip] with each backup line passed through [line]. */
    private fun rewrite(zip: ByteArray, line: (String) -> List<String>): ByteArray {
        val out = java.io.ByteArrayOutputStream()
        java.util.zip.ZipInputStream(zip.inputStream()).use { zin ->
            java.util.zip.ZipOutputStream(out).use { zout ->
                while (true) {
                    val e = zin.nextEntry ?: break
                    var bytes = zin.readBytes()
                    if (e.name.endsWith(".jsonl")) bytes = bytes.toString(Charsets.UTF_8).lines().flatMap(line).joinToString("\n").toByteArray()
                    zout.putNextEntry(java.util.zip.ZipEntry(e.name))
                    zout.write(bytes)
                    zout.closeEntry()
                }
            }
        }
        return out.toByteArray()
    }

    private fun obj(line: String) = Json.parseToJsonElement(line).jsonObject

    /** A shot from before the recipe boot: a flat row. */
    private fun flatShot(vm: MainViewModel, id: String, at: Long) {
        val history = VmHarness.library(vm).historyStoreForTest
        val shot = coffee.crema.history.StoredShot(
            id = id, completedAtMs = at, durationMs = 29_400, profileId = "p-1", profileName = "Example profile",
            doseG = 18f, doseSource = "scale", yieldG = 36f, yieldTargetG = 36f,
        )
        assertTrue(kotlinx.coroutines.runBlocking { history.save(listOf(shot)) }, "the flat shot")
        VmHarness.idleUntil("the flat row") { vm.ui.value.history[id] != null }
    }

    @Test fun `a Replace that changes a recipe shot's note also brings back an older flat shot missing here`() {
        val vm = session()
        val id = recipeShot(vm)
        flatShot(vm, "shot-old", 1_600_000_000_000)
        val library = VmHarness.library(vm)
        // Nothing of the recipe route on its way: an edit meanwhile is turned down.
        VmHarness.idleUntil("written") { library.recipeInputSettled && !library.recipeLibraryBlockedForTest }
        VmHarness.onMain("note") { library.updateShot(id, 0, "In the backup") }
        VmHarness.idleUntil("the note") { coreNote(vm, id) == "In the backup" }
        // The backup also holds an older flat shot this device never had.
        val backup = rewrite(assertNotNull(VmHarness.backupBytes(vm))) { line ->
            when {
                "\"id\":\"shot-old\"" in line -> listOf(line, line.replace("shot-old", "shot-older").replace("1600000000000", "1590000000000"))
                line.startsWith("{\"kind\":\"crema-backup/v1\"") -> listOf(Regex("\"shotCount\":(\\d+)").replace(line) { "\"shotCount\":${it.groupValues[1].toInt() + 1}" })
                else -> listOf(line)
            }
        }
        VmHarness.onMain("note") { library.updateShot(id, 0, "Changed here") }
        VmHarness.idleUntil("the note") { coreNote(vm, id) == "Changed here" }

        VmHarness.restore(vm, backup, MainViewModel.RestoreMode.WIPE)
        assertEquals("In the backup", coreNote(vm, id))
        assertNotNull(VmHarness.wholeOrNull(vm, "shot-older"), "the older shot is restored")
        assertNotNull(VmHarness.wholeOrNull(vm, "shot-old"))
    }

    @Test fun `a Replace from a backup with no curve keeps the recipe shot's curve here`() {
        val vm = session()
        val id = recipeShot(vm)
        val library = VmHarness.library(vm)
        VmHarness.onMain("note") { library.updateShot(id, 0, "In the backup") }
        VmHarness.idleUntil("the note") { coreNote(vm, id) == "In the backup" }
        val backup = rewrite(assertNotNull(VmHarness.backupBytes(vm))) { line ->
            if ("\"id\":\"$id\"" !in line || "\"record\"" !in line) listOf(line)
            else {
                val o = obj(line)
                val noCurve = kotlinx.serialization.json.JsonObject(o.getValue("record").jsonObject + ("samples" to kotlinx.serialization.json.JsonArray(emptyList())))
                listOf(kotlinx.serialization.json.JsonObject(o + ("record" to noCurve)).toString())
            }
        }
        VmHarness.onMain("note") { library.updateShot(id, 0, "Changed here") }
        VmHarness.idleUntil("the note") { coreNote(vm, id) == "Changed here" }

        VmHarness.restore(vm, backup, MainViewModel.RestoreMode.WIPE)
        // coreNote checks the curve is still inline.
        assertEquals("In the backup", coreNote(vm, id))
        assertEquals(1, VmHarness.whole(vm, id).samples.size)
    }

    @Test fun `a restore waits for a recipe shot still being saved, before it changes anything`() {
        val vm = session()
        // From before the recipe's shot: the Replace only removes its row, and overwrites none in the core's shape.
        flatShot(vm, "shot-old", 1_600_000_000_000)
        val empty = assertNotNull(VmHarness.backupBytes(vm))
        recipeShot(vm)
        val library = VmHarness.library(vm)
        val before = VmHarness.rows(vm).map { it.id }
        library.historyStoreForTest.recipeHeadPending = { true }
        try {
            VmHarness.onMain("the restore's plan") { vm.restoreBackupBytes(empty, MainViewModel.RestoreMode.WIPE) }
            runCatching { VmHarness.idleUntil("the restore stops") { vm.ui.value.userMessages.any { it.startsWith("Restore stopped") } } }
                .onFailure { throw AssertionError("said ${vm.ui.value.userMessages.takeLast(4)}, report ${vm.ui.value.restoreReport}", it) }
        } finally {
            library.historyStoreForTest.recipeHeadPending = { false }
        }
        val said = vm.ui.value.userMessages.last { it.startsWith("Restore stopped") }
        assertEquals("Restore stopped at shots: a recipe shot is still being saved; try again in a moment. Nothing was changed.", said)
        assertEquals(before, VmHarness.rows(vm).map { it.id })
    }

    @Test fun `a flat row the history refuses at step 7 stops the restore and says why`() {
        val vm = session()
        flatShot(vm, "shot-old", 1_600_000_000_000)
        val library = VmHarness.library(vm)
        VmHarness.onMain("note") { library.updateShot("shot-old", 0, "In the backup") }
        VmHarness.idleUntil("the note") { library.findShot("shot-old")!!.notes == "In the backup" }
        val backup = assertNotNull(VmHarness.backupBytes(vm))
        VmHarness.onMain("note") { library.updateShot("shot-old", 0, "Changed here") }
        VmHarness.idleUntil("the note") { library.findShot("shot-old")!!.notes == "Changed here" }
        // A capture turns up after the check before step 1: the store refuses the flat edit.
        val history = library.historyStoreForTest
        library.afterRestoreSeries = { history.recipeHeadPending = { true } }
        try {
            VmHarness.onMain("the restore's plan") { vm.restoreBackupBytes(backup, MainViewModel.RestoreMode.WIPE) }
            VmHarness.idleUntil("the restore stops") { vm.ui.value.userMessages.any { it.startsWith("Restore stopped") } }
        } finally {
            library.afterRestoreSeries = null
            history.recipeHeadPending = { false }
        }
        val said = vm.ui.value.userMessages.last { it.startsWith("Restore stopped") }
        assertTrue(said.startsWith("Restore stopped at shots: the history refused the backup’s shots (Recipe capture is pending)"), said)
    }

    /** history.db's row of [id] without its curve, as one that lost it, and a new session on it. */
    private fun withoutCurve(vm: MainViewModel, id: String): MainViewModel {
        val o = obj(raw(vm, id))
        val bare = kotlinx.serialization.json.JsonObject(o + ("record" to
            kotlinx.serialization.json.JsonObject(o.getValue("record").jsonObject + ("samples" to kotlinx.serialization.json.JsonArray(emptyList())))))
        val history = VmHarness.library(vm).historyStoreForTest
        history.truthUpsertForTest(bare.toString())
        kotlinx.coroutines.runBlocking { history.loadAll() }
        assertEquals(0, VmHarness.whole(vm, id).samples.size, "no curve here")
        return vm
    }

    @Test fun `a Merge fills the curve a recipe's shot lacks here, and keeps the note`() {
        val vm = session()
        val id = recipeShot(vm)
        val backup = assertNotNull(VmHarness.backupBytes(vm))
        val library = VmHarness.library(vm)
        VmHarness.onMain("note") { library.updateShot(id, 0, "Changed here") }
        VmHarness.idleUntil("the note") { coreNote(vm, id) == "Changed here" }
        withoutCurve(vm, id)
        VmHarness.restore(vm, backup, MainViewModel.RestoreMode.MERGE)
        // coreNote checks the curve is inline.
        assertEquals("Changed here", coreNote(vm, id))
        assertEquals(1, VmHarness.whole(vm, id).samples.size)
    }

    @Test fun `a note typed as the cup's checkpoint is queued lands`() {
        val vm = session()
        val id = recipeShot(vm)
        val library = VmHarness.library(vm)
        repeat(20) { n ->
            VmHarness.onMain("a change to write, then the note") {
                library.recipeCheckpoint(70_000L + n, System.currentTimeMillis())
                library.updateShot(id, 0, "Note $n")
            }
            VmHarness.idleUntil("note $n") { coreNote(vm, id) == "Note $n" }
        }
    }

    @Test fun `a shot the history refuses in a Merge is said, and the rest of the backup lands`() {
        val vm = session()
        val id = recipeShot(vm)
        flatShot(vm, "shot-old", 1_600_000_000_000)
        val backup = assertNotNull(VmHarness.backupBytes(vm))
        val library = VmHarness.library(vm)
        val history = library.historyStoreForTest
        withoutCurve(vm, id)
        val dose = history.row(id)!!.doseG
        // The recipe shot's row changes a recorded fact as the merge comes to write it.
        library.beforeRestoreRows = { history.put(listOf(history.row(id)!!.copy(doseG = 1f))) }
        try {
            VmHarness.onMain("the restore's plan") { vm.restoreBackupBytes(withAnother(backup), MainViewModel.RestoreMode.MERGE) }
            VmHarness.idleUntil("the restore") { vm.ui.value.userMessages.any { it.startsWith("Restored ") || it.startsWith("Restore stopped") } }
        } finally {
            library.beforeRestoreRows = null
        }
        val said = vm.ui.value.userMessages
        assertTrue(said.none { it.startsWith("Restore stopped") }, "$said")
        assertTrue("1 shot in the backup couldn't be restored" in said, "$said")
        assertNotNull(VmHarness.wholeOrNull(vm, "shot-new"), "the other shot landed")
        assertEquals(dose, history.row(id)!!.doseG, "the refused one stays as it was")
    }

    /** The backup with one more flat shot, "shot-new", this device never had. */
    private fun withAnother(zip: ByteArray) = rewrite(zip) { line ->
        when {
            "\"id\":\"shot-old\"" in line -> listOf(line, line.replace("shot-old", "shot-new").replace("1600000000000", "1590000000000"))
            line.startsWith("{\"kind\":\"crema-backup/v1\"") -> listOf(Regex("\"shotCount\":(\\d+)").replace(line) { "\"shotCount\":${it.groupValues[1].toInt() + 1}" })
            else -> listOf(line)
        }
    }
}
