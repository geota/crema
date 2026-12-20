- **A scheduled wake survives a dropped connection** — if the Bluetooth
  connection to the DE1 dropped just after it was made and before the wake
  was sent, the wake was lost for that day. It now goes out when the same DE1
  is connected again, up to 10 minutes after its time. On Android, tapping
  Keep awake just as "Sleep after" puts the DE1 to sleep now wakes it again
  instead of ending the background connection (#1029).
