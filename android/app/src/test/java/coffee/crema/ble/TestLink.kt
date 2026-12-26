package coffee.crema.ble

/** A link a test ends when it likes. */
internal class TestLink : BleLink() {
    @Volatile override var ended = false
}
