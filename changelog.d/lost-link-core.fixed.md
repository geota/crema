- **A stop pressed while the DE1 heats survives a dropped connection** — if the
  connection dropped before the stop arrived and came back with the DE1 still
  heating, the stop was forgotten and the shot could start. It is now sent
  again. The same goes for steam and hot water.
- **A scale that reconnects mid-shot isn't tared for the old connection** — a
  tare or timer start that got no answer before the scale dropped could be
  tried again once it was back, zeroing the coffee already in the cup. Now it
  isn't. If that tare was the shot's own, the shot ends by volume or time, not
  weight.
- **No late flush after steam** — with the automatic flush after steam on,
  steam that ended while the DE1 was disconnected started a flush on
  reconnecting. Crema now flushes only when it saw the steam end.
