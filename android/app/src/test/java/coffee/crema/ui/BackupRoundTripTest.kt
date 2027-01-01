package coffee.crema.ui

import coffee.crema.history.StoredShot
import coffee.crema.settings.AppPrefs
import coffee.crema.settings.toCommonSettings
import coffee.crema.settings.withCommonSettings
import coffee.crema.visualizer.wireShotJson
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/**
 * The backup restore parse [parseBackupBytes] — the core's `importBackupBytes` (the
 * host build, the same parser web restores with) plus the Android mapping.
 * Backup/restore is data-loss-adjacent: each tagged JSONL line must land in its
 * record bucket, and a malformed line must be skipped without dropping a whole
 * section. Runs without the ViewModel (the wipe/merge apply stays VM-side).
 */
class BackupRoundTripTest {
    private val json = Json { ignoreUnknownKeys = true }

    private fun line(kind: String, body: JsonObject = JsonObject(emptyMap())): String =
        json.encodeToString(JsonObject.serializer(), JsonObject(body + ("kind" to JsonPrimitive(kind))))

    /** A core-shape shot line, the way `backupBundleJson` emits it (issue 01). */
    private fun shotLine(id: String): String {
        val shot = StoredShot(id = id, completedAtMs = 1_700_000_000_000, durationMs = 28_000, rating = 4)
        val wire = wireShotJson(shot, forBackup = true)
        return json.encodeToString(JsonObject.serializer(), JsonObject(wire + ("kind" to JsonPrimitive("shot"))))
    }

    @Test
    fun `run lines retain opaque bytes through Android restore decoding`() {
        val run = """{ "id":"run:example", "updatedAt":123, "status":{"future":true}, "extra":[1,null] }"""
        val bundle = listOf(line("crema-backup/v1"), coffee.crema.core.backupRunLine(run)).joinToString("\n")
        assertEquals(listOf(run), parseBackupBytes(bundle.toByteArray(), json, 0L).runs)
    }

    @Test
    fun `dispatches every tagged line to its record bucket`() {
        val bundle = listOf(
            line("crema-backup/v1"),
            line("settings", buildJsonObject { put("common", buildJsonObject { }); put("_shell", "android") }),
            line("profileMeta", buildJsonObject { put("pinned", buildJsonArray { }); put("hiddenBuiltins", buildJsonArray { }) }),
            line("maintenance"),
            line("visualizerPrefs"),
            line("profile", buildJsonObject { put("id", "p1"); put("name", "Custom") }),
            shotLine("shot:t1"),
        ).joinToString("\n")

        val parsed = parseBackupBytes(bundle.toByteArray(), json, 0L)

        assertEquals(1, parsed.profiles.size)
        assertEquals(1, parsed.shots.size)
        assertEquals("shot:t1", parsed.shots.first().id)
        assertNotNull(parsed.common) // settings → common, filled over AppPrefs defaults
        assertNotNull(parsed.profileMeta)
        assertNotNull(parsed.maintenance)
        assertNotNull(parsed.visualizerPrefs)
    }

    @Test
    fun `the grinder's Devices switch rides the shared settings from either shell, off as well as on`() {
        fun settings(shell: String, on: Boolean?) = listOf(
            line("crema-backup/v1"),
            line("settings", buildJsonObject {
                put("common", buildJsonObject { on?.let { put("grinderInDevices", it) } })
                put("_shell", shell)
            }),
        ).joinToString("\n")
        fun restoredOver(shell: String, on: Boolean?) = AppPrefs(grinderInDevices = !(on ?: false))
            .withCommonSettings(parseBackupBytes(settings(shell, on).toByteArray(), json, 0L).common!!).grinderInDevices
        for (shell in listOf("android", "web")) {
            assertEquals(true, restoredOver(shell, true), shell)
            assertEquals(false, restoredOver(shell, false), shell)
            // Unset (off when backed up, or a backup from before the switch) reads as off.
            assertEquals(false, restoredOver(shell, null), shell)
        }
        assertEquals(null, AppPrefs().toCommonSettings().grinderInDevices)
        assertEquals(true, AppPrefs(grinderInDevices = true).toCommonSettings().grinderInDevices)
    }

    @Test
    fun `the grinder apply switch rides the shared settings from either shell, on unless turned off`() {
        fun settings(shell: String, on: Boolean?) = listOf(
            line("crema-backup/v1"),
            line("settings", buildJsonObject {
                put("common", buildJsonObject { on?.let { put("grinderApplySettings", it) } })
                put("_shell", shell)
            }),
        ).joinToString("\n")
        fun restoredOver(shell: String, on: Boolean?) = AppPrefs(grinderApplySettings = on ?: false)
            .withCommonSettings(parseBackupBytes(settings(shell, on).toByteArray(), json, 0L).common!!).grinderApplySettings
        for (shell in listOf("android", "web")) {
            assertEquals(true, restoredOver(shell, true), shell)
            assertEquals(false, restoredOver(shell, false), shell)
            // Unset (on when backed up, or a backup from before the switch) reads as on.
            assertEquals(true, restoredOver(shell, null), shell)
        }
        assertEquals(null, AppPrefs().toCommonSettings().grinderApplySettings)
        assertEquals(false, AppPrefs(grinderApplySettings = false).toCommonSettings().grinderApplySettings)
    }

    @Test
    fun `the scale-button map and its pill switch ride the shared settings both ways`() {
        val entry = coffee.crema.core.ButtonMapEntry(
            model = "Decent Scale", role = coffee.crema.core.ScaleRole.Cup, button = 2u.toUByte(), long = false,
            context = coffee.crema.core.ButtonContext.Manual, action = coffee.crema.core.ButtonAction.NextStep,
        )
        val prefs = AppPrefs(scaleButtons = listOf(entry), showButtonFeedback = false, scaleButtonsNudged = listOf("Skale II"))
        val common = prefs.toCommonSettings()
        assertEquals(listOf(entry), common.scaleButtons)
        assertEquals(false, common.showButtonFeedback)
        // Through a backup's settings line, onto a device with none.
        val bundle = listOf(
            line("crema-backup/v1"),
            line("settings", buildJsonObject {
                put("common", json.encodeToJsonElement(coffee.crema.core.CommonSettings.serializer(), common))
                put("_shell", "web")
            }),
        ).joinToString("\n")
        val restored = AppPrefs().withCommonSettings(parseBackupBytes(bundle.toByteArray(), json, 0L).common!!)
        assertEquals(listOf(entry), restored.scaleButtons)
        assertEquals(false, restored.showButtonFeedback)
        assertEquals(emptyList(), restored.scaleButtonsNudged, "the nudge is this device's, never backed up")
        // A backup from before the map restores the defaults.
        assertEquals(emptyList(), AppPrefs(scaleButtons = listOf(entry)).withCommonSettings(AppPrefs().toCommonSettings()).scaleButtons)
    }

    @Test
    fun `what is behind the graph rides the shared settings, unset while nothing`() {
        for (v in listOf(coffee.crema.core.GraphBehind.Marked, coffee.crema.core.GraphBehind.Last)) {
            val prefs = AppPrefs(graphBehind = v)
            assertEquals(v, AppPrefs().withCommonSettings(prefs.toCommonSettings()).graphBehind)
            assertEquals(null, prefs.withCommonSettings(AppPrefs().toCommonSettings()).graphBehind)
        }
        assertEquals(null, AppPrefs(graphBehind = coffee.crema.core.GraphBehind.Off).toCommonSettings().graphBehind)
    }

    @Test
    fun `turning each scale off with the DE1 rides the shared settings, unset while off`() {
        for ((cup, dose) in listOf(true to false, false to true)) {
            val prefs = AppPrefs(scaleOffOnSleep = cup, doseScaleOffOnSleep = dose)
            val back = AppPrefs().withCommonSettings(prefs.toCommonSettings())
            assertEquals(cup to dose, back.scaleOffOnSleep to back.doseScaleOffOnSleep)
            val off = prefs.withCommonSettings(AppPrefs().toCommonSettings())
            assertEquals(false to false, off.scaleOffOnSleep to off.doseScaleOffOnSleep)
        }
        assertEquals(null to null, AppPrefs().toCommonSettings().let { it.scaleOffOnSleep to it.doseScaleOffOnSleep })
    }

    @Test
    fun `the scales' shot-timer modes ride the shared settings, unset while none is picked`() {
        val modes = listOf(coffee.crema.core.ScaleTimerMode("Bookoo Mini", 1u), coffee.crema.core.ScaleTimerMode("Bookoo Ultra", 2u))
        val common = AppPrefs(scaleTimerModes = modes).toCommonSettings()
        assertEquals(modes, AppPrefs().withCommonSettings(common).scaleTimerModes)
        assertEquals(null, AppPrefs().toCommonSettings().scaleTimerModes)
        assertEquals(emptyList(), AppPrefs(scaleTimerModes = modes).withCommonSettings(AppPrefs().toCommonSettings()).scaleTimerModes)
    }

    @Test
    fun `skips a malformed JSONL line without dropping the rest`() {
        val bundle = listOf(
            line("crema-backup/v1"),
            "{ this is not valid json",
            line("profile", buildJsonObject { put("id", "p1") }),
            shotLine("shot:t2"),
        ).joinToString("\n")

        val parsed = parseBackupBytes(bundle.toByteArray(), json, 0L)

        assertEquals(1, parsed.profiles.size)
        assertEquals(1, parsed.shots.size)
    }

    @Test
    fun `tolerates a malformed bean line by skipping it`() {
        val bundle = listOf(
            line("crema-backup/v1"),
            line("bean", buildJsonObject { put("id", "b1") }), // missing required fields → skipped, not thrown
            line("profile", buildJsonObject { put("id", "p1") }),
        ).joinToString("\n")

        val parsed = parseBackupBytes(bundle.toByteArray(), json, 0L)

        assertEquals(0, parsed.beans.size)
        assertEquals(1, parsed.profiles.size)
    }

    @Test
    fun `reports no header for a non-Crema file`() {
        // The restore's gate: the plan reads the manifest's header (BackupBundle's parse has none).
        val bytes = line("profile", buildJsonObject { put("id", "p1") }).toByteArray()
        val header = json.parseToJsonElement(coffee.crema.core.scanBackupBytes(bytes, emptyList())).jsonObject["header"]
        assertTrue(header == null || header is kotlinx.serialization.json.JsonNull, "$header")
    }

    @Test
    fun `recipe lines restore with their credit and recipeMeta rides along`() {
        val recipe = buildJsonObject {
            put("id", "recipe:copy")
            put("name", "1 Cup V60 (copy)")
            put("method", "pourover")
            put("doseG", 15.0)
            put("waterG", 250.0)
            put("tempC", 100.0)
            put("steps", buildJsonArray { })
            put("notes", "Cafec Abaca filter\nTWW light roast")
            put("favourite", false)
            put("createdAt", 1)
            put("updatedAt", 1)
            put("deletedAt", kotlinx.serialization.json.JsonNull)
            put("credit", "Adapted from James Hoffmann — A Better 1 Cup V60 Technique (2022)")
            put("sourceUrl", "https://www.youtube.com/watch?v=1oB1oDrDkHM")
        }
        val bundle = listOf(
            line("crema-backup/v1"),
            line("recipe", recipe),
            line("recipeMeta", buildJsonObject {
                put("defaults", buildJsonObject { put("pourover", "recipe:copy") })
                put("hiddenBuiltins", buildJsonArray { })
            }),
        ).joinToString("\n")
        val parsed = parseBackupBytes(bundle.toByteArray(), json, 0L)
        assertEquals(1, parsed.recipes.size)
        val r = parsed.recipes.first()
        assertEquals("Adapted from James Hoffmann — A Better 1 Cup V60 Technique (2022)", r.credit)
        assertEquals("https://www.youtube.com/watch?v=1oB1oDrDkHM", r.sourceUrl)
        assertEquals("Cafec Abaca filter\nTWW light roast", r.notes)
        assertNotNull(parsed.recipeMeta)
        // A bundle from before recipes were backed up restores none.
        assertTrue(parseBackupBytes(line("crema-backup/v1").toByteArray(), json, 0L).recipes.isEmpty())
    }

    @Test
    fun `brewMethod lines restore custom methods and shots keep the label snapshot`() {
        val orb = buildJsonObject {
            put("id", "custom:01920000-0000-7000-8000-00000000abcd")
            put("label", "ORB")
            put("style", "percolation")
            put("icon", "funnel")
            put("createdAt", 1)
            put("updatedAt", 2)
        }
        val gone = buildJsonObject {
            put("id", "custom:gone")
            put("label", "Old brewer")
            put("style", "immersion")
            put("createdAt", 1)
            put("updatedAt", 3)
            put("deletedAt", 3)
        }
        val spoof = buildJsonObject {
            put("id", "pourover")
            put("label", "Spoof")
            put("createdAt", 1)
            put("updatedAt", 1)
        }
        val shot = StoredShot(
            id = "shot:orb",
            completedAtMs = 1_700_000_000_000,
            durationMs = 0,
            doseG = 15f,
            brewMethod = "custom:gone",
            brewMethodLabel = "Old brewer",
            waterG = 250f,
            brewTempC = 94f,
            recipeName = "Mine",
        )
        val wire = wireShotJson(shot, forBackup = true)
        val bundle = listOf(
            line("crema-backup/v1"),
            line("brewMethod", orb),
            line("brewMethod", gone),
            line("brewMethod", spoof),
            json.encodeToString(JsonObject.serializer(), JsonObject(wire + ("kind" to JsonPrimitive("shot")))),
        ).joinToString("\n")
        val parsed = parseBackupBytes(bundle.toByteArray(), json, 0L)
        assertEquals(listOf("ORB", "Old brewer"), parsed.customMethods.map { it.label })
        assertEquals(3L, parsed.customMethods[1].deletedAt)
        assertEquals(coffee.crema.core.BrewMethodStyle.Immersion, parsed.customMethods[1].style)
        val back = parsed.shots.single()
        assertEquals("custom:gone", back.brewMethod)
        assertEquals("Old brewer", back.brewMethodLabel)
        assertEquals(250f, back.waterG)
        assertEquals(94f, back.brewTempC)
        assertEquals("Mine", back.recipeName)
        // A bundle from before custom methods restores none.
        assertTrue(parseBackupBytes(line("crema-backup/v1").toByteArray(), json, 0L).customMethods.isEmpty())
    }

    @Test
    fun `a wrong-typed settings field doesn't drop the settings`() {
        val bundle = listOf(
            line("crema-backup/v1"),
            line("settings", buildJsonObject {
                put("common", buildJsonObject {
                    put("tempUnit", "F")
                    put("autoTare", "yes")
                    put("maxShotDurationS", 30)
                })
                put("_shell", "web")
            }),
        ).joinToString("\n")
        val common = assertNotNull(parseBackupBytes(bundle.toByteArray(), json, 0L).common)
        assertEquals("F", common.tempUnit)
        assertEquals(true, common.autoTare)
        assertEquals(30f, common.maxShotDurationS)
    }
}
