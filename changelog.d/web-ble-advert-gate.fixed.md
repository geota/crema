- **Web reconnects wait for the device, one connect at a time** — after a
  drop, the web app's automatic reconnect attempts now wait up to 10 s for the
  scale or DE1 to advertise before connecting, instead of connecting blind to
  a device that may be off (Retry now and coming back to the tab still connect
  at once; every fifth quiet wait, or a browser that can't watch, still tries
  a direct connect). Connects and service discovery across devices take turns,
  the DE1 first, so two scales and the machine no longer stall each other.
