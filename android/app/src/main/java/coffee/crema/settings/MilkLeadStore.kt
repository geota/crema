package coffee.crema.settings

import android.content.Context
import coffee.crema.persist.SafeFile
import coffee.crema.persist.SafeLoad
import coffee.crema.persist.eraseStore
import coffee.crema.persist.inSaveOrder
import coffee.crema.persist.loadItem
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import java.io.File

/**
 * File persistence for the milk thermometers' learned leads (#853, owner
 * decision P5): one opaque JSON document, owned by the core
 * (`de1_domain::MilkLeadModel`) and keyed by the thermometer's address.
 * Loaded into the core at startup, replaced whole on each `MilkLeadChanged`
 * ([SafeFile.write]: a kill mid-save leaves the old document or the new one).
 *
 * Device-local: an address means nothing on another device, so the in-app
 * backup never carries it (nothing adds it there). A document that doesn't
 * parse loads empty in the core and is learned again: no quarantine.
 */
class MilkLeadStore(private val dir: File) {
    constructor(context: Context) : this(context.filesDir)

    private val file get() = File(dir, FILE_NAME)

    suspend fun load(): String? = withContext(Dispatchers.IO) {
        (loadItem(file, what = null, open = true) { Json.parseToJsonElement(it); it } as? SafeLoad.Loaded)?.value
    }

    /** Throws when the document didn't reach the disk. */
    suspend fun save(json: String) {
        inSaveOrder(file) { SafeFile.write(file, json) }
    }

    /** Delete the document and its backup copy (Erase all data). */
    suspend fun erase() {
        inSaveOrder(file) { eraseStore(file) }
    }

    companion object {
        const val FILE_NAME = "milkLead.json"
    }
}
