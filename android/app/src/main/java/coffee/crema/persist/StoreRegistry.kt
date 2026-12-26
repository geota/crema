package coffee.crema.persist

import coffee.crema.restore.RestoreStep

/*
 * Every store this app keeps on the device, and what each whole-app operation
 * does with it: a backup, a restore, Erase all data, safe mode's "Reset
 * device", and the health a load records. Erase, the reset, the backup's
 * "nothing to back up" check and Drive's pre-damage copy, and the restore's
 * health and written-store lists iterate these entries instead of listing the
 * stores by hand, so a store one of them forgot (#1152, #1146, #1127, #964,
 * #760) can't happen again unnoticed: `StoreRegistryTest` fails when a file
 * name in the code isn't registered here, and each operation has a test that
 * it covers every entry.
 *
 * A new store: add its entry, say what each operation does with it, and add
 * its branch to the `when`s over [Store] and [Eraser] the compiler then asks for.
 */

/** Where a store's path is, under the app's own data. */
enum class StoreRoot {
    /** `Context.filesDir`. */
    FILES,

    /** `Context.noBackupFilesDir`. */
    NO_BACKUP,

    /** `databases/`, beside `filesDir`. */
    DATABASES,

    /** A `SharedPreferences` file, by its name. */
    SHARED_PREFS,

    /** `Context.getExternalFilesDir(null)`. */
    EXTERNAL,

    /** `Context.cacheDir`: the system may clear it, but nothing says when. */
    CACHE,
}

/** A file, or with [dir] a folder, a store owns; with [prefix], every top-level name that starts with [name] (its copies too). */
data class StorePath(val root: StoreRoot, val name: String, val dir: Boolean = false, val prefix: Boolean = false)

/** A backup's sections: the export envelope's keys, and the zip's photos. */
enum class BackupSection(val key: String) {
    PROFILES("profiles"),
    BEANS("beans"),
    ROASTERS("roasters"),
    GRINDERS("grinders"),
    CONTAINERS("containers"),
    SHOTS("shots"),
    RUNS("runs"),
    SETTINGS("settings"),
    PROFILE_META("profileMeta"),
    RECIPES("recipes"),
    RECIPE_META("recipeMeta"),
    CUSTOM_METHODS("customMethods"),
    MAINTENANCE("maintenance"),
    VISUALIZER_PREFS("visualizerPrefs"),
    FLOW_CALIBRATION("flowCalibration"),
    DELETED_SHOTS("deletedShots"),
    PHOTOS("images"),
}

/** What a restore plan changes, as [coffee.crema.restore.changedParts] reads it. */
enum class PlanPart { BEANS, ROASTERS, GRINDERS, CONTAINERS, PROFILES, RECIPES, CUSTOM_METHODS, RECIPE_META, PROFILE_META, SETTINGS, MAINTENANCE }

/**
 * How a restore treats a store: the engine [step] that writes it, the plan's
 * store name its [health] is reported under (null: the plan isn't told), and
 * the plan's parts that write it, which name it as written for Drive's
 * pre-damage copy ([coffee.crema.restore.writtenStores]).
 */
class RestoreRule(
    val step: RestoreStep,
    val health: String? = null,
    val writtenBy: Set<PlanPart> = emptySet(),
)

/** Safe mode's "Reset device" ([coffee.crema.diag.SafeMode.resetDevices]). */
enum class ResetRule {
    UNTOUCHED,

    /** Its remembered devices go, so none connects at the next launch; the rest stays. */
    FORGETS_DEVICES,
}

/**
 * Erase all data's calls, in the order they run. Each erases the stores
 * whose [Store.erase] names it, and says what it couldn't delete. Under
 * [StoreLock], like the rest of the erase.
 */
enum class Eraser {
    /** First: no recipe completion outlives the data it would land in (#1033 D). */
    RECIPE_CAPTURES,
    BEAN_LIBRARY,
    SHOT_HISTORY,
    CUSTOM_PROFILES,
    PINNED_PROFILES,
    HIDDEN_PROFILES,
    DELETED_SHOTS,
    PROFILE_USE,
    BEAN_PHOTOS,
    SHOT_DIAG,
    SHOT_CAPTURES,
    RECIPES,
    SETTINGS,

    /** After [SETTINGS], whose erase disarms the wake: the rest of its file. */
    WAKE_ALARM,

    MAINTENANCE,
    SAW_MODEL,
    FLOW_CALIBRATION,
    WARMUP_MODEL,
    MILK_LEAD,
    MILK_STOP,
    STEAM_CALIBRATION,
    CUP,
    VISUALIZER,
    DECENT,
    DRIVE,

    /** The broker password (#827); after [SETTINGS], whose erase turns MQTT off. */
    MQTT,
    RELAY,
    SCREENSAVER,
    WIDGET,
    BLE_CAPTURES,
    WATER_TRIAL,
    /** Never a stage a restore still holds. */
    RESTORE_STAGE,
    TEMP_FILES,
    CRASH_REPORTS,
}

private fun files(vararg names: String) = names.map { StorePath(StoreRoot.FILES, it) }

private fun dirs(vararg names: String) = names.map { StorePath(StoreRoot.FILES, it, dir = true) }

private fun cacheDirs(vararg names: String) = names.map { StorePath(StoreRoot.CACHE, it, dir = true) }

private fun prefs(name: String) = listOf(StorePath(StoreRoot.SHARED_PREFS, name))

/**
 * The stores. The ones a restore reports health for come first, in the order
 * the plan is told (its first refusal names the store).
 */
enum class Store(
    val paths: List<StorePath>,
    /** The backup's sections it fills: none when a backup leaves it out ([why]). */
    val backup: Set<BackupSection> = emptySet(),
    /** How a restore writes it: null when nothing in a backup lands here. */
    val restore: RestoreRule? = null,
    /** The erase call that deletes it: null when Erase all data keeps it ([why]). */
    val erase: Eraser?,
    /** The erase writes it again, as a new install has it. */
    val reseeds: Boolean = false,
    val reset: ResetRule = ResetRule.UNTOUCHED,
    /** Its load records its health ([Stores.record]) for its first path: what a restore and the backup's gaps read. */
    val health: Boolean = false,
    /** Daily Drive backup keeps its copy from before this store was kept aside as damaged. */
    val drivePin: Boolean = false,
    /** Why a backup leaves it out, or the erase keeps it. */
    val why: String = "",
) {
    SHOT_HISTORY(
        files("shots.json", "history-store.json", "history-rows-snapshot.jsonl.gz", "history-pending.jsonl", "history-sqlite.json") +
            dirs("shot-series", "history-sqlite") + StorePath(StoreRoot.DATABASES, "shots.db", prefix = true),
        backup = setOf(BackupSection.SHOTS, BackupSection.RUNS),
        // The history's own health (its mode, a lost store), not one file's.
        restore = RestoreRule(RestoreStep.SHOTS, health = "shots"),
        erase = Eraser.SHOT_HISTORY,
        health = true,
    ),
    BEAN_LIBRARY(
        files("beanLibrary.json"),
        backup = setOf(BackupSection.BEANS, BackupSection.ROASTERS, BackupSection.GRINDERS, BackupSection.CONTAINERS),
        restore = RestoreRule(RestoreStep.BEANS, health = "beans", writtenBy = setOf(PlanPart.BEANS, PlanPart.ROASTERS, PlanPart.GRINDERS, PlanPart.CONTAINERS)),
        erase = Eraser.BEAN_LIBRARY,
        health = true,
        drivePin = true,
    ),
    CUSTOM_PROFILES(
        files("customProfiles.json"),
        backup = setOf(BackupSection.PROFILES),
        restore = RestoreRule(RestoreStep.PROFILES, health = "profiles", writtenBy = setOf(PlanPart.PROFILES)),
        erase = Eraser.CUSTOM_PROFILES,
        health = true,
        drivePin = true,
    ),
    RECIPE_LIBRARY(
        files("recipes.json"),
        backup = setOf(BackupSection.RECIPES),
        restore = RestoreRule(RestoreStep.RECIPES, health = "recipes", writtenBy = setOf(PlanPart.RECIPES, PlanPart.RECIPE_META)),
        erase = Eraser.RECIPES,
        health = true,
        drivePin = true,
    ),
    BREW_METHODS(
        files("brew-methods.json"),
        backup = setOf(BackupSection.CUSTOM_METHODS),
        restore = RestoreRule(RestoreStep.RECIPES, health = "customMethods", writtenBy = setOf(PlanPart.CUSTOM_METHODS)),
        erase = Eraser.RECIPES,
        health = true,
        drivePin = true,
    ),
    RECIPE_META(
        files("recipe-meta.json"),
        backup = setOf(BackupSection.RECIPE_META),
        restore = RestoreRule(RestoreStep.RECIPES, health = "recipeMeta", writtenBy = setOf(PlanPart.RECIPE_META)),
        erase = Eraser.RECIPES,
        health = true,
    ),
    SETTINGS(
        files("prefs.json"),
        backup = setOf(BackupSection.SETTINGS),
        restore = RestoreRule(RestoreStep.SETTINGS, health = "settings", writtenBy = setOf(PlanPart.SETTINGS)),
        erase = Eraser.SETTINGS,
        reset = ResetRule.FORGETS_DEVICES,
        health = true,
        drivePin = true,
    ),
    MAINTENANCE(
        files("maintenance.json"),
        backup = setOf(BackupSection.MAINTENANCE),
        restore = RestoreRule(RestoreStep.SETTINGS, health = "maintenance", writtenBy = setOf(PlanPart.MAINTENANCE)),
        erase = Eraser.MAINTENANCE,
        reseeds = true,
        health = true,
        drivePin = true,
    ),
    PINNED_PROFILES(
        files("pinnedProfiles.json"),
        backup = setOf(BackupSection.PROFILE_META),
        restore = RestoreRule(RestoreStep.PROFILES, health = "profileMeta", writtenBy = setOf(PlanPart.PROFILE_META)),
        erase = Eraser.PINNED_PROFILES,
        health = true,
        drivePin = true,
    ),
    HIDDEN_PROFILES(
        files("hiddenProfiles.json"),
        backup = setOf(BackupSection.PROFILE_META),
        restore = RestoreRule(RestoreStep.PROFILES, health = "profileMeta", writtenBy = setOf(PlanPart.PROFILE_META)),
        erase = Eraser.HIDDEN_PROFILES,
        health = true,
        drivePin = true,
    ),
    FLOW_CALIBRATION(
        files("flowCalibration.json", "flowCalibration.corrupt.json"),
        backup = setOf(BackupSection.FLOW_CALIBRATION),
        restore = RestoreRule(RestoreStep.SETTINGS, health = "flowCalibration"),
        erase = Eraser.FLOW_CALIBRATION,
        health = true,
    ),
    VISUALIZER(
        files("visualizer.json"),
        // Its sync preferences; the sign-in stays on this device.
        backup = setOf(BackupSection.VISUALIZER_PREFS),
        restore = RestoreRule(RestoreStep.SETTINGS),
        erase = Eraser.VISUALIZER,
        health = true,
    ),
    DELETED_SHOTS(
        files("deletedShots.json"),
        backup = setOf(BackupSection.DELETED_SHOTS),
        // Right after the shots.
        restore = RestoreRule(RestoreStep.SHOTS),
        erase = Eraser.DELETED_SHOTS,
        health = true,
    ),
    BEAN_PHOTOS(
        dirs("bean-images-v2", "bean-images") + StorePath(StoreRoot.FILES, "bean-images-old", dir = true, prefix = true) +
            // The camera's original, until it's stored.
            cacheDirs("bean-capture"),
        backup = setOf(BackupSection.PHOTOS),
        restore = RestoreRule(RestoreStep.PHOTOS),
        erase = Eraser.BEAN_PHOTOS,
    ),
    OLD_BREW_RECIPES(
        files("brew-recipes.json"),
        erase = Eraser.RECIPES,
        drivePin = true,
        why = "moved into recipes.json at the first launch that has it",
    ),
    RECIPE_NOTICE(files("recipe-notice.json"), erase = Eraser.RECIPES, why = "the one-time notice of that move"),
    RECIPE_CAPTURE_JOURNAL(
        files("recipeCapturePending.json"),
        erase = Eraser.BEAN_LIBRARY,
        why = "a recipe shot on its way in: a backup waits for it",
    ),
    RECIPE_INBOX(dirs("recipe-inbox"), erase = Eraser.RECIPE_CAPTURES, why = "recipe shots on their way in: a backup waits for them"),
    RECIPE_REFUSED(files("recipeCaptureRefused.json"), erase = Eraser.RECIPE_CAPTURES, why = "recipe shots the history refused, for the report"),
    RECIPE_RESERVE(listOf(StorePath(StoreRoot.NO_BACKUP, "recipeCaptureReserve.bin")), erase = null, why = "free space held for a recipe shot; it holds no data"),
    PROFILE_USE(prefs("crema.profileUse"), erase = Eraser.PROFILE_USE, why = "when each profile was last used, on this device"),
    SHOT_DIAG(files("last-shot.txt"), erase = Eraser.SHOT_DIAG, why = "the last shot's diagnostic"),
    SHOT_CAPTURES(dirs("shot-captures"), erase = Eraser.SHOT_CAPTURES, why = "each shot's replayable capture, on this device"),
    WATER_TRIAL(dirs("water-trial"), erase = Eraser.WATER_TRIAL, why = "a nightly's log of the hot water after a shot, for a bug report"),
    HOT_WATER_MARKER(files("hot-water.json"), erase = Eraser.SETTINGS, why = "a marker of the settings' hot-water fields"),
    SAW_MODEL(files("sawModel.json", "sawModel.corrupt.json"), erase = Eraser.SAW_MODEL, why = "learned on this machine"),
    WARMUP_MODEL(files("warmupModel.json"), erase = Eraser.WARMUP_MODEL, why = "learned on this machine"),
    MILK_LEAD(files("milkLead.json"), erase = Eraser.MILK_LEAD, why = "learned on this machine"),
    MILK_STOP(files("milkStop.json"), erase = Eraser.MILK_STOP, why = "learned on this machine"),
    STEAM_CALIBRATION(files("steamCalibration.json"), erase = Eraser.STEAM_CALIBRATION, why = "learned on this machine"),
    CUP(files("cup.json"), erase = Eraser.CUP, why = "the cup on the scale now"),
    DECENT(files("decent.json"), erase = Eraser.DECENT, health = true, why = "a sign-in and its sync state, on this device"),
    DRIVE(files("drive.json"), erase = Eraser.DRIVE, health = true, why = "a sign-in and its sync state, on this device"),
    MQTT(files("mqtt.json"), erase = Eraser.MQTT, why = "the broker password, sealed on this device"),
    MQTT_SETTINGS(
        files("mqtt-settings.json"),
        backup = setOf(BackupSection.SETTINGS),
        // Written after the settings; a damaged one never stops a restore.
        restore = RestoreRule(RestoreStep.SETTINGS, writtenBy = setOf(PlanPart.SETTINGS)),
        erase = Eraser.MQTT,
        health = true,
    ),
    RELAY_KEY(
        files("relay-v4.json"),
        erase = Eraser.RELAY,
        reseeds = true,
        why = "this device's relay key and pairings: the erase makes a new key, as a new install would",
    ),
    RELAY_OLD(
        files("proxy-pairing.json", "deviceId") + dirs("relay-lost"),
        erase = Eraser.RELAY,
        why = "older relay pairings, and keys kept aside",
    ),
    SCREENSAVER(
        listOf(
            StorePath(StoreRoot.NO_BACKUP, "saver/appearance.json"), StorePath(StoreRoot.NO_BACKUP, "saver/folder.json"),
            // The last forecast, with the place's rounded position.
            StorePath(StoreRoot.NO_BACKUP, "saver/weather.json"),
            // The last headlines. Their feeds' links are in appearance.json.
            StorePath(StoreRoot.NO_BACKUP, "saver/feeds.json"),
            // Only its own folders in `copied/`, one per photo source.
            StorePath(StoreRoot.NO_BACKUP, "saver/copied/device", dir = true), StorePath(StoreRoot.NO_BACKUP, "saver/copied/google-photos", dir = true),
        ) + cacheDirs("saver/folder", "saver/folder-input", "saver/picker-input"),
        // Its headlines only (#830): the photos, look and weather are this device's own.
        backup = setOf(BackupSection.SETTINGS),
        restore = RestoreRule(RestoreStep.SETTINGS, writtenBy = setOf(PlanPart.SETTINGS)),
        erase = Eraser.SCREENSAVER,
        health = true,
    ),
    BLE_CAPTURES(
        dirs("captures") + StorePath(StoreRoot.EXTERNAL, "captures", dir = true),
        erase = Eraser.BLE_CAPTURES,
        why = "Bluetooth session recordings for a bug report",
    ),
    WAKE_ALARM(
        prefs("classic-wake-alarm"),
        erase = Eraser.WAKE_ALARM,
        why = "the scheduled wake and the DE1 it was armed for, on this device",
    ),
    WIDGET(
        listOf(StorePath(StoreRoot.NO_BACKUP, "widget.json")),
        erase = Eraser.WIDGET,
        why = "what the home-screen widget last showed, on this device",
    ),
    STOLEN_SERIALS(files("stolenSerials.json"), erase = null, why = "a cache of Decent's public list"),
    RELAY_PORT(files("relayPort"), erase = null, why = "the port this hub bound last, so a remote's saved address still reaches it"),
    RESTORE_MARKER(files("restore-pending.json"), erase = null, why = "a restore's own record, which it finishes or clears"),
    RESTORE_STAGE(
        // In the cache: a Drive download, and where older builds staged one.
        listOf(StorePath(StoreRoot.NO_BACKUP, "restore-photos", dir = true)) + cacheDirs("restore-photos") +
            StorePath(StoreRoot.CACHE, "restore-drive-", prefix = true) +
            listOf("restore-picked.crema", "restore-drive.crema").map { StorePath(StoreRoot.CACHE, it) },
        erase = Eraser.RESTORE_STAGE,
        why = "a picked backup and its photos, staged for its restore",
    ),
    SHARED_FILES(cacheDirs("share", "kept-aside"), erase = Eraser.TEMP_FILES, why = "copies of what the user shared, for the app that took them"),
    BACKUP_TEMP(listOf(StorePath(StoreRoot.CACHE, "backup-tmp-", prefix = true)), erase = Eraser.TEMP_FILES, why = "a backup being built"),
    IMPORT_TEMP(listOf(StorePath(StoreRoot.CACHE, "archive", prefix = true)), erase = Eraser.TEMP_FILES, why = "an archive being imported"),
    CRASH_REPORTS(
        listOf("diag/last-crash.txt", "diag/last-crash.txt.tmp", "diag/rust-panic.log").map { StorePath(StoreRoot.FILES, it) },
        erase = Eraser.CRASH_REPORTS,
        why = "crash reports, for a bug report the user shares",
    ),
    BOOT_MARKER(
        files("diag/boot-in-progress"),
        erase = null,
        why = "safe mode's boot marker: it holds no data, and a crash in this boot must still reach safe mode",
    ),
    NOTIFICATION_SWITCHES(prefs("crema_notifications"), erase = null, why = "which notifications are on, on this device"),
    BACKUP_STAMPS(prefs("crema.backup"), erase = null, why = "when this device last saved a backup, for the reminder"),
    FIRMWARE_MARKER(prefs("crema.firmware"), erase = null, why = "a firmware update's marker, for recovery after a failed flash"),
    ;

    /** The file whose health a load records ([health]), under `filesDir`. */
    val healthFile: String get() = paths.first().name

    companion object {
        /** The backup's sections some store fills. */
        val backupSections: Set<BackupSection> get() = entries.flatMapTo(LinkedHashSet()) { it.backup }

        /** The stores a restore reports health for, in the order the plan is told. */
        val restoreHealth: List<Store> get() = entries.filter { it.restore?.health != null }

        /** The erase calls some store needs, in their order. */
        val erasers: List<Eraser> get() = Eraser.entries.filter { e -> entries.any { it.erase == e } }

        /** The files Drive's daily backup keeps a copy from before a damage of. */
        val drivePinFiles: List<String> get() = entries.filter { it.drivePin }.map { it.healthFile }
    }
}
