- **Wake and Sleep on the home-screen widget** — one tap wakes the DE1, or
  puts it to sleep, without opening Crema; the widget says "Waking…", then the
  time to ready, or why it couldn't. Not on a remote, whose hub drives the
  DE1. Android (#824).
- **A Wake asked while the DE1 was going to sleep** now waits up to 10 minutes
  for the connection if it drops, and says so if it couldn't reach the DE1
  (#1029).
- **A Wake or Sleep waiting for your DE1** is dropped when you forget that DE1
  or connect another, so it never reaches the wrong machine (#824).
- **A Sleep the DE1 didn't confirm** is now said on the widget and in a
  notification, when you asked for it without opening Crema (#824).
