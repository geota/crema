package coffee.crema.settings

import coffee.crema.MainSources
import coffee.crema.core.settingsRegistryJson
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/**
 * The [Setting] enum against the core's settings registry (#663, the
 * guardrail of #606): one table for both shells. Every Android setting is a
 * core row with the same group, remote rule, store and snapshot fields; every
 * core row Android shows for real is in the enum; every "Soon" row names a
 * row marked a placeholder for Android; and a setting held in memory has a
 * user setter only when the registry marks it per-session.
 */
class SettingsRegistryCoreTest {
    private val rows: Map<String, JsonObject> =
        Json.parseToJsonElement(settingsRegistryJson()).jsonArray
            .map { it.jsonObject }
            .associateBy { it.str("key")!! }

    private fun JsonObject.str(key: String): String? = this[key]?.takeUnless { it is JsonNull }?.jsonPrimitive?.content
    private fun JsonObject.android(): String = this["android"]!!.jsonObject.str("kind")!!

    private fun group(g: SettingGroup) = when (g) {
        SettingGroup.A_MACHINE -> "machine"
        SettingGroup.B_SESSION -> "session"
        SettingGroup.C_PERSONAL -> "personal"
    }

    private fun onRemote(o: OnRemote) = when (o) {
        OnRemote.RELAYED -> "relayed"
        OnRemote.READ_ONLY -> "readOnly"
        OnRemote.LOCAL -> "local"
    }

    private fun mirror(m: MirrorSource) = when (m) {
        MirrorSource.SNAPSHOT -> "snapshot"
        MirrorSource.SCALE_ECHO -> "scaleEcho"
        MirrorSource.NONE_AVAILABLE -> "noneAvailable"
        MirrorSource.NONE -> "notMirrored"
    }

    private fun store(s: SettingStore) = when (s) {
        SettingStore.APP_PREFS -> "appPrefs"
        SettingStore.LIBRARY -> "library"
        SettingStore.MEMORY -> "memory"
        SettingStore.MACHINE -> "machine"
        SettingStore.SCALE -> "scale"
        SettingStore.MAINTENANCE -> "maintenance"
        SettingStore.VISUALIZER -> "visualizer"
        SettingStore.DECENT -> "decent"
    }

    @Test
    fun `every setting is the core's row`() {
        for (s in Setting.entries) {
            val row = rows[s.name] ?: error("$s isn't in the core registry")
            assertEquals("real", row.android(), "$s")
            assertEquals(group(s.group), row.str("group"), "$s group")
            assertEquals(onRemote(s.onRemote), row.str("onRemote"), "$s onRemote")
            assertEquals(mirror(s.mirroredVia), row.str("mirroredVia"), "$s mirroredVia")
            assertEquals(store(s.store), row.str("store"), "$s store")
            assertEquals(s.snapshotField, row.str("snapshotField"), "$s snapshotField")
            assertEquals(s.snapshotExtras, row["snapshotExtras"]!!.jsonArray.map { it.jsonPrimitive.content }, "$s snapshotExtras")
            assertEquals(s.adoptable, row["adoptable"]!!.jsonPrimitive.boolean, "$s adoptable")
            // A shared setting is stored in AppPrefs under its own name.
            row.str("commonField")?.let { assertEquals(it, s.storeField, "$s commonField") }
        }
        val real = rows.filterValues { it.android() == "real" }.keys
        assertEquals(real, Setting.entries.map { it.name }.toSet(), "core rows Android shows (left) vs the enum (right)")
    }

    @Test
    fun `every Soon row names an Android placeholder`() {
        val placeholders = rows.filterValues { it.android() == "placeholder" }.keys
        val soon = Regex("""soon = "([A-Z_]+)"""")
        val named = MainSources.kotlinFiles().flatMap { (_, text) -> soon.findAll(text).map { it.groupValues[1] } }.toSet()
        assertTrue(named.isNotEmpty())
        assertEquals(placeholders, named, "placeholder rows (left) vs the keys Soon rows name (right)")
    }

    @Test
    fun `a setting held in memory has a user setter only when per-session`() {
        for (s in Setting.entries.filter { it.store == SettingStore.MEMORY && it.setters.isNotEmpty() }) {
            val perSession = rows[s.name]!!["perSession"]!!.jsonPrimitive.boolean
            assertTrue(perSession || s in MEMORY_SETTER_KNOWN, "$s is held in memory with a setter: store it, or mark it per-session")
        }
        for (s in MEMORY_SETTER_KNOWN.keys) {
            assertEquals(SettingStore.MEMORY, s.store, "$s: fixed, take it off the list")
        }
    }

    private companion object {
        /** Known findings, each with its fix. */
        val MEMORY_SETTER_KNOWN = mapOf(
            // Android keeps the override in the UI state only (#651).
            Setting.LINE_FREQUENCY to "#651",
            // Persisted by DriveSync's own state, which the registry doesn't list.
            Setting.DRIVE_COPIES_KEEP to "DriveSync state",
        )
    }
}
