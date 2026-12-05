- **A pinned mains frequency stays pinned on Android** — 50 or 60 Hz now
  survives a restart and a disconnect, and travels in Android backups (#651).
- **Calibration waits for a quiet machine** — a calibration is refused
  until the machine's state has been heard on the current connection, and
  while a steam, water, flush or shot request is still on its way, so it
  can't land as a flow starts (#631).
