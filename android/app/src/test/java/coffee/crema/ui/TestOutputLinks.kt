package coffee.crema.ui

import coffee.crema.ble.BleLink

/** Links that never end, except those a test gives. */
internal fun testLinks(de1: BleLink = BleLink.Always, scale: BleLink = BleLink.Always) =
    OutputLinks(de1, scale, doseScale = BleLink.Always, grinder = BleLink.Always)
