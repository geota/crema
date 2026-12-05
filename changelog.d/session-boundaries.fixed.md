- **A shot whose end went unheard no longer carries into the next** — if the
  machine's report that a shot had ended was lost over Bluetooth, the app kept
  the shot open while the machine sat idle, and the next shot could run on
  without its own stop. When the machine's samples show no flow for 5
  seconds, the app now asks the machine its state, and an idle answer ends
  the shot.
- **No tare while the machine can't be heard before the pour** — if the
  connection to the machine dropped during preheat and the pour began before
  it came back, the coffee reaching the cup could be tared away as a cup put
  down late. The app now tares only while it hears the machine before the
  pour; a shot-start tare still waiting then leaves the shot to its volume
  limit or backstop instead.
