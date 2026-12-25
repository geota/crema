package coffee.crema.beans

import coffee.crema.core.BagGrindSettingsEdit
import coffee.crema.core.BagGrindSettingsEdited
import coffee.crema.core.BagGrindSettingsView
import coffee.crema.core.GrinderPreset
import coffee.crema.core.GrinderSettable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull

/*
 * The bag editor's grinder settings on a saved grind (grind-by-weight GW3):
 * what the fields show, and what an edit makes of the row's settings. The
 * rules are the core's (`bag_grind_settings`), as on web; this only crosses
 * the bridge.
 */

private val settingsJson = Json { ignoreUnknownKeys = true }

private fun presetsJson(presets: List<GrinderPreset>?): String =
    presets?.let { settingsJson.encodeToString(ListSerializer(GrinderPreset.serializer()), it) } ?: "null"

private fun rowJson(settings: JsonElement?): String = (settings ?: JsonNull).toString()

/** What [presetId]'s model can be set to over Bluetooth, or null (core `grinder_settable_for`). */
fun grinderSettable(presetId: String?): GrinderSettable? =
    runCatching {
        coffee.crema.core.grinderSettableJson(presetId?.takeIf { it.isNotBlank() })
            ?.let { settingsJson.decodeFromString(GrinderSettable.serializer(), it) }
    }.getOrNull()

/** What the fields show for a row's stored [settings], with the connected grinder's [presets]. */
fun bagGrindSettingsView(settings: JsonElement?, presets: List<GrinderPreset>?): BagGrindSettingsView =
    settingsJson.decodeFromString(
        BagGrindSettingsView.serializer(),
        coffee.crema.core.bagGrindSettingsViewJson(rowJson(settings), presetsJson(presets)),
    )

/** What [edit] makes of a row's stored [settings] on a grinder of catalogue entry [presetId]. */
fun editBagGrindSettings(
    settings: JsonElement?,
    edit: BagGrindSettingsEdit,
    presetId: String?,
    presets: List<GrinderPreset>?,
): BagGrindSettingsEdited =
    settingsJson.decodeFromString(
        BagGrindSettingsEdited.serializer(),
        coffee.crema.core.editBagGrindSettingsJson(
            rowJson(settings),
            settingsJson.encodeToString(BagGrindSettingsEdit.serializer(), edit),
            presetId?.takeIf { it.isNotBlank() },
            presetsJson(presets),
        ),
    )
