package coffee.crema.settings

import android.content.Context
import coffee.crema.persist.SafeFile
import coffee.crema.persist.SafeLoad
import coffee.crema.persist.eraseStore
import coffee.crema.persist.inSaveOrder
import coffee.crema.persist.loadItem
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import java.io.File

/** Whether a milk probe may stop steam, and at what temperature (#857, decision X57). */
@Serializable
data class MilkStopAnswer(
    /** Null: not asked yet. */
    val stop: Boolean? = null,
    val atC: Float = START_C,
) {
    companion object {
        /** "Stop at", °C: de1app's default, and the Finish a recipe's Steam step allows. */
        const val START_C = 60f
        const val LEAST_C = 40f
        const val MOST_C = 75f
    }
}

/**
 * File persistence for [MilkStopAnswer]. Device-local, like the probe's own
 * pairing: no backup carries a yes to another device. Only a clear yes counts:
 * a file that doesn't read is no answer, and no copy of an older one is kept,
 * so a yes since taken back never returns.
 */
class MilkStopStore(private val dir: File) {
    constructor(context: Context) : this(context.filesDir)

    private val file get() = File(dir, FILE_NAME)

    suspend fun load(): MilkStopAnswer = withContext(Dispatchers.IO) {
        val read = (loadItem(file, what = null, open = true) { Json.decodeFromString(MilkStopAnswer.serializer(), it) } as? SafeLoad.Loaded)?.value
            ?: MilkStopAnswer()
        if (read.atC in MilkStopAnswer.LEAST_C..MilkStopAnswer.MOST_C) read else read.copy(atC = MilkStopAnswer.START_C)
    }

    /** Save what [answer] reads when this save's turn comes. When that fails the old one goes too, and this throws. */
    suspend fun save(answer: () -> MilkStopAnswer) = inSaveOrder(file) {
        try {
            SafeFile.write(file, Json.encodeToString(MilkStopAnswer.serializer(), answer()), keepBackup = false)
        } catch (e: Exception) {
            SafeFile.erase(file)
            throw e
        }
    }

    /** Delete it (Erase all data). */
    suspend fun erase() {
        inSaveOrder(file) { eraseStore(file) }
    }

    companion object {
        const val FILE_NAME = "milkStop.json"
    }
}
