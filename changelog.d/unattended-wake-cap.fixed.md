- **A background wake still sleeps after a dropped connection** — with Sleep
  after set to Never, a widget or scheduled wake that lost its Bluetooth link
  right after waking the DE1 used to leave it awake with no time limit. It now
  keeps the 2-hour limit across the reconnect (and a second drop), and the
  background notice waits for the reconnect instead of giving up. A reconnect
  that finds the DE1 still asleep ends the wake, so a later wake at the
  machine keeps your own setting. Sleep now and Keep awake appear once the
  DE1 is awake. Android and web.
- **Sleep after works after a reconnect** — when the DE1 reconnected in the
  same state it had before the drop, the idle timer could wait for good
  instead of putting it to sleep. Android and web.
