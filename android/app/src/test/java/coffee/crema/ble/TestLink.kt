package coffee.crema.ble

import kotlinx.coroutines.CompletableJob
import kotlinx.coroutines.Job

/** A link a test ends when it likes. */
internal class TestLink : BleLink() {
    override val over: CompletableJob = Job()
    override val ended get() = over.isCompleted

    fun end() {
        over.complete()
    }
}
