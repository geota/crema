- **A background wake still sleeps after a dropped connection** — with Sleep
  after set to Never, a widget or scheduled wake that lost its Bluetooth link
  right after waking the DE1 used to leave it awake with no time limit. It now
  keeps the 2-hour limit across the reconnect, and the background notice
  waits for the reconnect instead of giving up. Sleep now and Keep awake
  appear once the DE1 is awake. Android and web.
