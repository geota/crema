package coffee.crema.beans

import android.content.Context
import coffee.crema.core.Bean
import coffee.crema.persist.SafeFile
import java.io.File

/**
 * Bean bag photos on disk — the Android side of the cross-shell `.crema.zip`
 * photo carriage (mirrors web `$lib/bean/image-storage`).
 *
 * One JPEG/PNG file per bean under `filesDir/bean-images-v2/`, keyed BY BEAN ID. A
 * bean record only carries a small `Bean.imageRef` marker ("this bag has a
 * photo"); the bytes live here. The actual file is always resolved by **bean
 * id**, never by parsing `imageRef` — so a backup stays cross-shell-clean:
 *
 *  - a `.crema.zip` carries each photo as `images/<rawBeanId>` (RAW id, e.g.
 *    `images/bean:abc`); on disk it lands at [beanImageFile] = a filesystem-safe
 *    form of that same id ([sanitize]).
 *  - a web backup's `imageRef` (`idb:bean-image:…`) and an Android one
 *    (`file:bean-image:…`) differ, but both shells find the photo by id.
 *
 * One [sanitize]/[beanImageFile] pair keeps capture (Phase C), the zip restore
 * ([coffee.crema.restore.prepareBackup] stages a zip's photos, and the restore's
 * step 3 puts them here) and the zip backup (Phase D) byte-for-byte aligned.
 */
object BeanImageStore {
    /** The photos, by [sanitize]d bean id. A new folder (#722): every file in
     *  it has the collision-free name, so nothing ever guesses a file's era. */
    private const val DIR = "bean-images-v2"

    /** Where photos were kept under the old, colliding names ([legacyName]),
     *  until [migrateLegacyNames] moves them out. */
    private const val LEGACY_DIR = "bean-images"

    /** The old folder once migrated, with the files no bag claimed. Kept, not
     *  deleted: a library that loaded short must not cost a photo. A later
     *  migration (the old folder back again) sets its own aside as
     *  `bean-images-old-2`, `-3`, …, never over this one. */
    private const val MIGRATED_DIR = "bean-images-old"

    /** Under `cacheDir`: the photo the camera takes, until [put] stores it. */
    private const val CAPTURE_DIR = "bean-capture"

    /** Where the camera writes [beanId]'s new photo (pure path; does no I/O). */
    fun captureFile(context: Context, beanId: String): File =
        File(File(context.cacheDir, CAPTURE_DIR), sanitize(beanId) + ".jpg")

    /** The Android-local `imageRef` marker for a bean that has a stored photo.
     *  Device-specific (web uses `idb:bean-image:`); never trusted across shells. */
    fun refForBean(beanId: String): String = "file:bean-image:$beanId"

    /**
     * The filename for a bean id, filesystem-safe and collision-free: ASCII
     * letters, digits and `-` stay, every other UTF-8 byte (`:`, `_` and `.`
     * included) becomes `_xx`, its hex. Two ids never share a file: the old
     * rule mapped every other character to `_`, so a crafted bag `bean_a`
     * landed on `bean:a`'s photo, and deleting either deleted both (#722
     * review). One rule for capture, restore, import and backup, so all agree
     * on where a bean's photo lives.
     */
    fun sanitize(beanId: String): String = buildString {
        for (b in beanId.toByteArray(Charsets.UTF_8)) {
            val c = b.toInt() and 0xFF
            val plain = c in 'A'.code..'Z'.code || c in 'a'.code..'z'.code || c in '0'.code..'9'.code || c == '-'.code
            if (plain) append(c.toChar()) else append('_').append("%02x".format(c))
        }
    }

    /** The filename the rule before #722 gave [beanId] (every other character as `_`). */
    internal fun legacyName(beanId: String): String = beanId.replace(Regex("[^A-Za-z0-9._-]"), "_")

    /**
     * Move the photos kept under the old names into the new folder, once
     * (#722 review). For each bag, its old-named file in `bean-images/` is
     * renamed (atomically, one file at a time) to its new name in
     * `bean-images-v2/`; then the old folder, with whatever no bag claimed,
     * is renamed `bean-images-old/` (or `bean-images-old-2/`, … when an
     * earlier one is there): that is the mark that it's done. With no
     * bags at all (a library that couldn't load) it waits for a launch that
     * has them. A crash part-way leaves
     * the old folder, still holding only old-named files, so the next launch
     * finishes the rest; after that it finds no old folder and does nothing.
     * Reading only the old folder by old name and writing only the new one by
     * new name, it never mistakes one era's name for the other's.
     *
     * [beanIds] are the library's bags, tombstones included, those with a
     * photo first: when two ids shared one old file (the collision this
     * fixes), the first keeps it and [log] says so.
     */
    fun migrateLegacyNames(context: Context, beanIds: List<String>, log: (String) -> Unit = {}) =
        migrateLegacyNamesIn(File(context.filesDir, LEGACY_DIR), File(context.filesDir, DIR), File(context.filesDir, MIGRATED_DIR), beanIds, log)

    /** [migrateLegacyNames] from [legacyDir] into [dir] (pure file I/O, unit-tested); [stopAfter] simulates a crash. */
    internal fun migrateLegacyNamesIn(
        legacyDir: File,
        dir: File,
        doneDir: File,
        beanIds: List<String>,
        log: (String) -> Unit = {},
        stopAfter: Int? = null,
    ) {
        if (!legacyDir.exists() || beanIds.isEmpty()) return
        dir.mkdirs()
        val claimedBy = HashMap<String, String>()
        var moved = 0
        for (id in beanIds) {
            val old = legacyName(id)
            val first = claimedBy.putIfAbsent(old, id)
            if (first != null) {
                log("Bag photos: $id and $first shared one photo file; $first keeps it")
                continue
            }
            val from = File(legacyDir, old)
            val to = File(dir, sanitize(id))
            if (!from.isFile || to.exists()) continue
            if (stopAfter != null && moved >= stopAfter) throw IllegalStateException("simulated crash after $moved photos")
            if (from.renameTo(to)) moved++ else log("Bag photos: couldn't move $id's photo to the new folder")
        }
        // Never over an earlier migration's kept-aside files (the old folder
        // comes back after a downgrade and upgrade, or a transfer from an
        // older build): a second one gets a name of its own.
        var target = doneDir
        var n = 2
        while (target.exists()) target = File(doneDir.parentFile, "${doneDir.name}-${n++}")
        // A rename that fails leaves the old folder: the next launch tries again.
        if (!legacyDir.renameTo(target)) log("Bag photos: couldn't set the old photo folder aside; the next launch tries again")
    }

    /**
     * The bags whose old-named photo the migration moves: only those whose
     * record says it has a photo (#730). A bag whose photo was removed while
     * the migration waited has no ref; its old file stays set aside rather
     * than coming back to disk, and into backups, under the new name. Those
     * with a photo keep their order, so a shared old file goes to the first.
     */
    fun photoClaimants(beans: List<Bean>): List<String> = beans.filter { it.imageRef != null }.map { it.id }

    /**
     * Bring back photos a migration set aside (#730): a bag whose record says
     * it has a photo, with no file under the new name, takes its old-named
     * file from `bean-images-old/` (or `-2`, …) when one is there. That
     * happens when the library loaded from an older copy at the migration (a
     * bag added in the last save was missing, so nothing claimed its photo),
     * or when a single file's move failed. Cheap when nothing is missing.
     */
    fun recoverSetAside(context: Context, beans: List<Bean>, log: (String) -> Unit = {}) {
        val keptAside = context.filesDir.listFiles { f -> f.isDirectory && (f.name == MIGRATED_DIR || f.name.startsWith("$MIGRATED_DIR-")) }
            ?.sortedBy { it.name }.orEmpty()
        recoverSetAsideIn(File(context.filesDir, DIR), keptAside, photoClaimants(beans), log)
    }

    /** [recoverSetAside] over [keptAside] into [dir] (pure file I/O, unit-tested). */
    internal fun recoverSetAsideIn(dir: File, keptAside: List<File>, beanIds: List<String>, log: (String) -> Unit = {}) {
        if (keptAside.isEmpty()) return
        for (id in beanIds) {
            val to = File(dir, sanitize(id))
            if (to.exists()) continue
            val from = keptAside.map { File(it, legacyName(id)) }.firstOrNull { it.isFile } ?: continue
            dir.mkdirs()
            if (from.renameTo(to)) log("Bag photos: brought $id's photo back from ${from.parentFile?.name}")
            else log("Bag photos: couldn't bring $id's photo back from ${from.parentFile?.name}; the next launch tries again")
        }
    }

    /** The on-disk photo file for a bean (pure path — may not exist; does no I/O). */
    fun beanImageFile(context: Context, beanId: String): File =
        File(File(context.filesDir, DIR), sanitize(beanId))

    /** Whether a bean has a non-empty photo on disk. */
    fun exists(context: Context, beanId: String): Boolean =
        beanImageFile(context, beanId).let { it.isFile && it.length() > 0L }

    /** Persist a bean's photo bytes, creating the dir + atomically replacing any
     *  previous one (a kill mid-write never leaves a half photo). */
    fun put(context: Context, beanId: String, bytes: ByteArray) {
        SafeFile.writeBytes(beanImageFile(context, beanId), bytes)
    }

    /** Delete every stored bag photo, and the camera's originals (Settings ▸ Erase all data). */
    fun deleteAll(context: Context) {
        deleteAllIn(File(context.filesDir, DIR))
        deleteAllIn(File(context.filesDir, LEGACY_DIR))
        deleteAllIn(File(context.cacheDir, CAPTURE_DIR))
        context.filesDir.listFiles { f -> f.name == MIGRATED_DIR || f.name.startsWith("$MIGRATED_DIR-") }
            ?.forEach { deleteAllIn(it) }
    }

    /** Delete the photo directory [dir] and everything in it (pure file I/O, unit-tested). */
    internal fun deleteAllIn(dir: File) {
        dir.deleteRecursively()
    }

    /** Drop a bean's photo, if any. */
    fun delete(context: Context, beanId: String) {
        beanImageFile(context, beanId).delete()
    }
}
