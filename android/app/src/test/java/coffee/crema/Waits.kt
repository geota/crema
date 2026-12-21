package coffee.crema

/**
 * Wait on real threads (a socket, a BLE fake, an IO dispatcher) until [done]
 * holds, polling; fail with [what] after [timeoutMs]. For tests without the
 * Robolectric main looper: a VM test waits with `VmHarness.idleUntil`, which
 * also runs the looper. Never wait a fixed time for app state: it is either
 * too short on a loaded machine (a flaky test) or longer than needed.
 */
internal fun waitUntil(what: String, timeoutMs: Long = 10_000, done: () -> Boolean) {
    val deadline = System.nanoTime() + timeoutMs * 1_000_000
    while (!done()) {
        check(System.nanoTime() < deadline) { "Timed out after ${timeoutMs}ms waiting for $what" }
        Thread.sleep(5) // sleep-ok: the poll interval
    }
}
