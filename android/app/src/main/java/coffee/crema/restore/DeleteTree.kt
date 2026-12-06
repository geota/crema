package coffee.crema.restore

import java.io.File
import java.nio.file.Files

/**
 * Delete [file] and everything under it, as [File.deleteRecursively] does,
 * but a tree that vanishes part-way (another delete got there first) is not
 * an error. Kotlin's walk asserts that a directory it has just seen still is
 * one, and with assertions on (unit tests) that AssertionError escaped a
 * restore stage's cleanup (CI run 47668765610). A link is removed, never
 * followed. True when nothing is left.
 */
internal fun deleteTree(file: File): Boolean {
    if (!Files.isSymbolicLink(file.toPath())) file.listFiles()?.forEach { deleteTree(it) }
    return file.delete() || !file.exists()
}
