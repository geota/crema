- **Scheduled wake windows hold off the idle sleep** — while a scheduled
  wake keeps the machine awake, Crema's idle sleep waits for the window to
  end, as de1app does, and editing the schedule (another day, say) no
  longer cuts today's window short (#678).
- **Your Bengle's wake-time limit is shown** — when a schedule makes more
  wake times than a Bengle can hold (32), the editor says how many won't
  wake it; the first 32 are still sent (#678).
