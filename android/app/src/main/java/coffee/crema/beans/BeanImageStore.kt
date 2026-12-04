package coffee.crema.beans

import android.content.Context
import coffee.crema.persist.SafeFile
import java.io.File

/**
 * Bean bag photos on disk — the Android side of the cross-shell `.crema.zip`
 * photo carriage (mirrors web `$lib/bean/image-storage`).
 *
 * One JPEG/PNG file per bean under `filesDir/bean-images/`, keyed BY BEAN ID. A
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
    private const val DIR = "bean-images"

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
     * Rename photos stored under the old rule ([legacyName]) to [sanitize]'s,
     * once per launch, before any photo is read. [beanIds] are the library's
     * bags, tombstones included, those with a photo first: when two ids shared
     * one old file, the first keeps it (the other's photo was already lost to
     * the collision). A file whose name is some bag's new name stays put.
     */
    fun migrateLegacyNames(context: Context, beanIds: List<String>) =
        migrateLegacyNamesIn(File(context.filesDir, DIR), beanIds)

    /** [migrateLegacyNames] in [dir] (pure file I/O, unit-tested). */
    internal fun migrateLegacyNamesIn(dir: File, beanIds: List<String>) {
        if (!dir.isDirectory) return
        val newNames = beanIds.mapTo(HashSet()) { sanitize(it) }
        val claimed = HashSet<String>()
        for (id in beanIds) {
            val old = legacyName(id)
            val new = sanitize(id)
            if (old == new || old in newNames || !claimed.add(old)) continue
            val from = File(dir, old)
            val to = File(dir, new)
            if (from.isFile && !to.exists()) from.renameTo(to)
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

    /** Delete every stored bag photo (Settings ▸ Erase all data). */
    fun deleteAll(context: Context) {
        deleteAllIn(File(context.filesDir, DIR))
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
