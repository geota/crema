package coffee.crema.ui

import coffee.crema.ble.BleLink

/** Links that never end, except the one a test gives. */
internal fun testLinks(de1: BleLink = BleLink.Always) = OutputLinks(de1, BleLink.Always, BleLink.Always, BleLink.Always)
