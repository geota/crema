package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.SaverPlace
import coffee.crema.persist.Stores
import coffee.crema.saver.SaverBackground
import coffee.crema.saver.SaverFeed
import coffee.crema.saver.SaverPrefs
import coffee.crema.saver.headlinesForBackup
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowLog
import java.io.File
import java.util.zip.ZipInputStream
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** The saver's headlines in a backup (#830): the feeds with their links, and the switches; nothing else of the saver. */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class SaverHeadlinesBackupVmTest {
    private val store = ViewModelStore()
    private val secret = "synthetic-secret-token"
    private val url = "https://feeds.example.org/a.xml?key=$secret"
    private val file get() = File(VmHarness.app().noBackupFilesDir, "saver/appearance.json")

    @After fun clear() = VmHarness.end(store)

    private val mine = SaverPrefs(
        background = SaverBackground.Black, weatherOn = true, weatherPlace = SaverPlace("Lisbon", "Lisbon, Portugal", 38.72, -9.14),
        headlinesOn = true, wikipediaOn = false, headlinesAtOnce = 2,
        feeds = listOf(SaverFeed("key-1", url, "feeds.example.org", "Coffee notes")),
    )

    private fun started(prefs: SaverPrefs? = null): MainViewModel {
        prefs?.let { file.apply { parentFile!!.mkdirs() }.writeText(coreJson.encodeToString(SaverPrefs.serializer(), it)) }
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        return vm
    }

    private fun MainViewModel.saverPrefs(): SaverPrefs {
        VmHarness.idleUntil("the saver") { saver.state.value.ready && !saver.state.value.busy }
        return saver.state.value.prefs
    }

    private fun settingsLine(zip: ByteArray): JsonObject = ZipInputStream(zip.inputStream()).use { z ->
        generateSequence { z.nextEntry }.first { it.name == "backup.jsonl" }
        z.readBytes().decodeToString().lines().first { "\"kind\":\"settings\"" in it }.let { coreJson.parseToJsonElement(it).jsonObject }
    }

    private fun bundle(headlines: String, shell: String = "android") = listOf(
        """{"kind":"crema-backup/v1","createdAt":1,"beanCount":0}""",
        """{"kind":"settings","_shell":"$shell","common":{"maxShotDurationS":45},"headlines":$headlines}""",
    ).joinToString("\n").toByteArray()

    @Test
    fun `a backup has the feeds and switches, and nothing else of the saver`() {
        // Never opened the saver or its settings in this session.
        val vm = started(mine)
        val line = settingsLine(assertNotNull(VmHarness.backupBytes(vm)))
        assertEquals(
            coreJson.parseToJsonElement("""{"on":true,"wikipedia":false,"atOnce":2,"feeds":[{"url":"$url","name":"Coffee notes"}]}"""),
            line["headlines"],
        )
        assertFalse("Lisbon" in line.toString() || "key-1" in line.toString())
    }

    @Test
    fun `it comes back on another device, whose own saver stays`() {
        val backup = bundle(mine.headlinesForBackup().toString())
        val theirs = SaverPrefs(background = SaverBackground.Photos, brightness = 40)
        val vm = started(theirs)
        ShadowLog.clear()
        VmHarness.restore(vm, backup, MainViewModel.RestoreMode.WIPE)
        val now = vm.saverPrefs()
        assertEquals(theirs, now.copy(headlinesOn = false, wikipediaOn = true, headlinesAtOnce = 1, feeds = emptyList()))
        assertEquals(mine.headlinesForBackup(), now.headlinesForBackup())
        assertEquals("feeds.example.org", now.feeds.single().host)
        assertEquals(now, coreJson.decodeFromString(SaverPrefs.serializer(), file.readText()))
        // The link is in no log, notice or report.
        assertTrue(ShadowLog.getLogs().none { secret in it.msg.orEmpty() || secret in it.throwable?.stackTraceToString().orEmpty() })
        assertFalse(secret in vm.ui.value.toString())
    }

    @Test
    fun `its own backup comes back over it, and the feed keeps its key`() {
        val vm = started(mine)
        val backup = assertNotNull(VmHarness.backupBytes(vm))
        vm.saver.update { it.copy(headlinesOn = false, feeds = it.feeds + SaverFeed("key-2", "https://other.example.org/", "other.example.org", "Other")) }
        vm.saverPrefs()
        VmHarness.restore(vm, backup, MainViewModel.RestoreMode.WIPE)
        assertEquals(mine, vm.saverPrefs())
    }

    @Test
    fun `none, and a merge over ones set up here change nothing`() {
        val vm = started(mine)
        val other = """{"on":false,"wikipedia":true,"feeds":[]}"""
        VmHarness.restore(vm, bundle("null"), MainViewModel.RestoreMode.WIPE)
        VmHarness.restore(vm, bundle(other), MainViewModel.RestoreMode.MERGE)
        assertEquals(mine, vm.saverPrefs())
    }

    @Test
    fun `a web backup's headlines come back here, and its MQTT settings don't`() {
        val vm = started()
        val mqtt = vm.mqtt.settings.value
        val web = bundle(mine.headlinesForBackup().toString(), shell = "web").decodeToString()
            .replace("\"headlines\":", "\"mqtt\":{\"url\":\"ws://broker.local:1884\"},\"headlines\":")
        VmHarness.restore(vm, web.toByteArray(), MainViewModel.RestoreMode.WIPE)
        assertEquals(mine.headlinesForBackup(), vm.saverPrefs().headlinesForBackup())
        assertEquals(mqtt, vm.mqtt.settings.value)
    }

    @Test
    fun `each restored link is checked as a pasted one, and a bad field is its default`() {
        val vm = started()
        val good = (1..7).joinToString(",") { """{"url":"https://f$it.example.org/","name":"F$it"}""" }
        val rows = """{"url":"file:///data/x"},{"url":"https://a:b@example.org/"},{"url":7},"x",{"name":"none"},""" +
            """{"url":"http://plain.example.org/","name":"\u202eevil\n"},{"url":"https://plain.example.org/"},{"url":"https://bare.example.org/","name":3},$good"""
        VmHarness.restore(vm, bundle("""{"on":"maybe","wikipedia":false,"atOnce":99,"feeds":[$rows]}"""), MainViewModel.RestoreMode.WIPE)
        val now = vm.saverPrefs()
        assertFalse(now.headlinesOn)
        assertFalse(now.wikipediaOn)
        assertEquals(3, now.headlinesAtOnce)
        assertEquals(
            listOf("https://plain.example.org/" to "evil", "https://bare.example.org/" to "bare.example.org") + (1..3).map { "https://f$it.example.org/" to "F$it" },
            now.feeds.map { it.url to it.name },
        )
    }

    @Test
    fun `never set up, a backup has none, and a damaged file is named as missing`() {
        assertNull(SaverPrefs().headlinesForBackup())
        file.apply { parentFile!!.mkdirs() }.writeText("""{"feeds":[{"url":"$url"""")
        val vm = started()
        vm.saverPrefs()
        assertEquals(listOf("screensaver settings"), Stores.unhealthy())
        // Not kept aside, where it could be shared with its link.
        assertEquals(listOf("appearance.json"), file.parentFile!!.list()!!.filter { "appearance" in it })
        vm.saver.update { it.copy(headlinesOn = true) }
        vm.saverPrefs()
        assertEquals(emptyList(), Stores.unhealthy())
        assertEquals(0, settingsLine(assertNotNull(VmHarness.backupBytes(vm)))["headlines"]!!.jsonObject["feeds"]!!.jsonArray.size)
    }
}
