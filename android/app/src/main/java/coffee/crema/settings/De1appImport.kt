package coffee.crema.settings

import coffee.crema.core.CommonSettings
import coffee.crema.core.SettingsImportPlan
import coffee.crema.core.planSettingsTdbImport
import kotlinx.serialization.json.Json

/**
 * Import a de1app `settings.tdb` (#656), as the web does
 * (`web/src/lib/settings/de1app-import.ts`). The core plans it
 * (`plan_settings_tdb_import`): the file's fields laid over these prefs'
 * common settings, through the Settings clamps, with each change listed.
 * Nothing is saved until the user confirms; then [withDe1appImport] gives the
 * prefs to apply like a restore (pushed to the core, machine settings re-sent).
 */
sealed interface De1appImportReview {
    /** Nothing to import: the file doesn't parse, or holds nothing new. */
    data class Note(val message: String) : De1appImportReview

    /** The changes to confirm. */
    data class Changes(
        val plan: SettingsImportPlan,
        val title: String,
        val body: String,
        val confirmLabel: String,
    ) : De1appImportReview
}

const val NOT_A_SETTINGS_TDB = "This isn't a de1app settings.tdb file."
const val NOTHING_TO_IMPORT = "Nothing in this file that Crema can use."
const val ALREADY_IMPORTED = "Crema already has every setting in this file."

/** The row's gate note on a remote: the hub's device imports. */
const val DE1APP_IMPORT_REMOTE_NOTE = "Import on the machine's device"

private val importJson = Json { ignoreUnknownKeys = true }

/** The plan for [text] over these prefs, and what the dialog says. */
fun AppPrefs.reviewDe1appImport(text: String): De1appImportReview {
    val plan = try {
        importJson.decodeFromString(
            SettingsImportPlan.serializer(),
            planSettingsTdbImport(text, importJson.encodeToString(CommonSettings.serializer(), toCommonSettings())),
        )
    } catch (e: Exception) {
        return De1appImportReview.Note(NOT_A_SETTINGS_TDB)
    }
    if (plan.changes.isEmpty()) {
        return De1appImportReview.Note(if (plan.unchanged.isNotEmpty()) ALREADY_IMPORTED else NOTHING_TO_IMPORT)
    }
    val lines = plan.changes.map { "${it.label}: ${it.from} → ${it.to}" }.toMutableList()
    if (plan.skipped.isNotEmpty()) {
        lines += ""
        lines += "Not imported, no Crema setting takes them: ${plan.skipped.joinToString(", ")}."
    }
    val n = plan.changes.size
    return De1appImportReview.Changes(
        plan = plan,
        title = "Import de1app settings",
        body = lines.joinToString("\n"),
        confirmLabel = "Import $n setting${if (n == 1) "" else "s"}",
    )
}

/** These prefs with a confirmed [plan]'s settings; Android-only extras kept. */
fun AppPrefs.withDe1appImport(plan: SettingsImportPlan): AppPrefs = withCommonSettings(plan.common)

/** The toast after saving [plan]. */
fun de1appImportedMessage(plan: SettingsImportPlan): String {
    val n = plan.changes.size
    return "Imported $n setting${if (n == 1) "" else "s"} from de1app"
}
