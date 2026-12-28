# Known limits

Rare cases Crema accepts for now. Each needs unusual timing, a failed file
operation, a killed app or an uncommon setup. Most were found by reading the
code and have never been seen in use. Open an issue for one only if it shows up
for real.

Add new ones here, one bullet each: what has to happen, and what the person
sees. This list replaces #1273; the fuller wording of the older entries is in
that issue and in #965, #1015 and #1017.

## Shots and bags

- **Killed between a bag's save and its shot's save:** repeating the edit can
  take the dose off the bag twice. An ordinary shot has the same brief gap
  (#1015, #1017).
- **Shots from before bag debits were recorded:** moving or editing one can
  credit its whole dose to the bag (#1017).
- **Changing between the tablet and phone layouts** can drop an unsaved shot
  edit without asking (#1017).
- **After two failed saves** a shot waits in the pending journal, and a backup
  leaves it out without saying so (#1015).
- **Android, a shot thrown away as too short and kept with Undo** can be lost if
  the app is killed before it is written (#1369).
- **Android, a grind saved for a bag while a finished recipe shot can't be
  written** goes back to the shot's grind, with auto-save on, if the app also
  restarts before the shot is written (#1372).
- **Android, a damaged file of an older version's half-done bag debits:** shots
  keep waiting to be saved. Nothing is deleted; only the log says why (#1372).
- **Web, a page that dies in the few milliseconds** between a shot ending and
  its first write loses that shot (#1371).
- **Web, a browser that dies between a waiting shot's two writes** keeps the
  shot without its curve. A shot waits only while the history can't take it
  (#1343).
- **Web, going back to an older version while an edited shot waits** can lose the
  edit (#1343).
- **Web, not yet on `history.db`:** a shot's row is written a moment after the
  shot ends, with no other copy, so closing the page in that moment can lose it
  (#1334).
- **Web, storage full and then an internal error:** a finished shot still only in
  the core goes with that core (#1361).

## History

- **Web, going back to an older version and recovering there** after the
  browser lost the history files: the next newer version still looks for the
  file it had before and says the history is lost. The shots saved meanwhile
  stay in the older version's file (#1343).
- **Safari, the private file system failing for a moment at the start, with the
  browser's local storage cleared too,** looks the same as a private window, so
  Crema can open the older store for that visit. The next start looks again
  (#1343).
- **Web, a shot deleted while the history is only just opening, with the
  browser's storage full:** if the page also closes before the delete lands, the
  shot is back at the next start (#1343).
- **Web, Erase all in the first seconds of a start,** while Crema still looks for
  its history: that search can keep a history file from being removed (#1343).
- **Web, the first visit on a slow connection** (about 5 Mbps or less): Crema
  starts without recipes after 10 seconds. They come with a reload once the app is
  stored for offline use (#1343).
- **Web, storage that doesn't answer on the very first visit:** once it does,
  Crema can need one tap on Reload before recipes work (#1343).
- **Web, tapping Reload on "Recipes are ready" while an import, export or upload
  runs** cuts it off. Crema doesn't reload by itself once someone has used the
  page (#1343).
- **A weight of exactly 0.0 g** before the first drops shows as "—" in the chart
  readout, and the weight line starts at the first other sample. Yield and every
  stored number are unchanged (#1293).
- **A curve with no frame numbers** reads back as frame 0 (#1293).
- **A device whose move to `history.db` never passed** keeps the older way of
  saving shots until that path is retired (#483, #1297).

## Recipes

- **A step this version doesn't know,** in an imported recipe: End is refused, so
  the run comes back as running. No released version makes such a step.
- **Two shots on one step,** only from inconsistent history in a restore: Undo of
  "Not part of a recipe" links the first shot there too (#1225).
- **Android, an Undo delivered twice** after the shot was taken out again puts it
  back (#1225).
- **Two devices with the same two-shot run:** a shot taken out on one can come
  back when a backup from the other is merged. It can be taken out again (#1225).
- **A guided run saved by an older version** has no record of the target its shot
  stopped at, so hot water × that shot uses the step's own profile (#1370).
- **A recipe shot waiting when the history is lost** can take its dose from the
  bag twice, only if the daily copy that is restored has the bag's weight from
  after the shot but not the shot (#1343).
- **Web, the core restarting while Undo of an aborted recipe shot is on offer:**
  the Undo fails (#1361).
- **Seconds set for one cup on a Steam step that goes by milk** can't be saved to
  the recipe. When Save makes a copy of a built-in recipe, they are dropped
  without a word (#1494).
- **After a restore,** each brewing method's default recipe can count as made at
  the time of the restore, because the default is the recipe made last. The
  order of recent recipes can change. The recipes and their defaults are kept.

## Containers and tares

- **Something added while a vessel is off the scale** can count as Beverage, only
  if the shot opens with the vessel still off and it goes back on, fuller, during
  preheat. The stop isn't affected (#925).
- **A container that weighs exactly what a waiting one left with** is taken for
  it, within two minutes. Picking the right one corrects it (#925).
- **A tare the scale ignored:** if 20 g or more is lifted while Crema waits for
  that tare, weights are off by that load. "No container" or a reconnect clears
  it (#1360).
- **A tare from the app before the load settled:** a jug recognised, filled and
  tared within about a second can read 0 g of milk (#1360).
- **The scale's own button on the empty pan,** within two minutes of lifting a
  tared vessel, reads as that vessel coming back (#1360).
- **An unknown container within 20 g of the tared weight** gets no "Which
  container?" prompt. Picking by long-press works (#1360).
- **A container picked just before a shot, with auto-tare off:** if 5 g or less
  was already measured and another container is then picked, the shot stops early
  by that amount (#1420).
- **A remote can say the weight stop is off when the hub's is on:** auto-tare off
  and more than 5 g measured into a tared container. The hub still stops the shot
  by weight (#1420).

## Scale buttons

- **A scale that sends a short and a long press for one hold** would act twice:
  Start / stop shot would start a shot and cancel it. No scale is known to do
  this (#1446).

## Dropped connections

- **A scale that drops just after the shot's own tare** can leave that shot
  without its stop at weight. Volume and time still end it (X82).
- **A scale that drops as its timer is started** can show 0 or an old time for
  that shot. Crema's own shot time is right (X82).
- **A stop pressed before the drop** can rarely reach a shot started at the
  machine meanwhile, when Crema can't tell the two apart (X82).
- **A scale that restarts with coffee already in the cup** during the shot's
  first tare can end the shot late. One that drops while the DE1 heats can be
  tared on its first reading back, before it has settled again.

## Steam

- **Steam pressed at the machine just after its time changed** can run with the
  old time, if the new one is still on its way to the DE1. The run's record says
  what the steam really ran to (#1355).
- **Another jug within 1 g of the first,** after the scale's connection drops, is
  taken for the first. Lifting it and putting it back corrects it (#1355).
- **Two Steam steps over a restart:** the first step's jug, still on the scale,
  can be taken for the second step's milk (#1355).
- **A weigh that moves less than 1 g over a reconnect** isn't a new weigh, even
  when it crosses a limit (#1355).
- **Killed between a weigh and its save:** the run comes back with what was set
  before that weigh (#1355).
- **A weigh on a recipe nobody set anything on** isn't saved, so a restart loses
  it (#1355).
- **Milk on both scales as the DE1's connection drops:** the older of the two
  jugs can give the time (#1355).
- **A lost shot marked done with no saved shot, then the last Steam step:** the
  close can drop the finished run, its steam included (#1355).
- **No calibration and no seconds in the recipe:** a personal steam time of 1 to
  4 s is used as it is, below the 5 s minimum (#1355).
- **"Update from this" on a step changed from milk to a time after the run** can
  still offer that steam's length as its seconds (#1355).

- **The jug weighed in the moment between Start and the steam beginning** can
  still change the steam time, though the card says it can't any more (#1500).
- **Steam that ends while the DE1 is disconnected** gets no automatic flush
  (X82).

## Hot water

- **The scale drops out, and the DE1 misses the smaller limit Crema then sends**
  (the retry too) while it stays connected: water started at the group head can
  run to the 250 ml set before. Crema doesn't stop it, so stop it by hand (#864).
- **Another app that changes the DE1's settings while a water step waits,** more
  than the water amount: Crema can send its own settings again each time (#864).

## Sleep, wake and remote commands

- **A killed app, or a disconnect longer than the window's timeout,** loses
  unattended sleep enforcement (#1015).
- **A sleep Crema sends by itself** isn't checked again just before it goes, so
  one still queued could reach the DE1 after a flow has started (#1029).
- **Android, a Stop behind an unanswered read:** a Stop goes ahead of waiting
  writes, but not of a read already sent to the DE1. If the DE1 doesn't answer
  that read, the Stop waits for it, up to 3 seconds (#1438).
- **Android, a wake sent just as the connection drops:** with no app open, the
  background service and its notification can stay up to ten minutes longer than
  needed. Nothing is sent to the DE1 in that time (#1352).
- **Android, a command given as its device's connection drops** isn't sent after
  the reconnect. So the scale's own timer can keep running or show an old time, a
  scheduled sleep can be missed, and a shot whose automatic tare was lost isn't
  stopped at its weight; its volume and time limits still work.
- **Web** has the same limits, also for a command given while the device
  reconnects.
- **Android, a phone that stalls across a quick reconnect** may drop a good link
  once more, skip a connect sweep or answer a remote's read from the new
  connection (#1465).
- **Android, a device that changes its Bluetooth services while connected** is
  reconnected (#1465).
- **Start, then Stop, then a drop before the machine reports the start:** the Stop
  isn't sent after the reconnect. The machine's own control stops it.
- **A Stop lost to a drop, and another pour of the same kind started meanwhile:**
  if Crema can't tell the two apart after the reconnect, it stops the new one.
- **A scale setting lost to a drop:** Crema says so. For the anti-mistouch setting
  and the auto-stop of a single mode it then still shows the new value, as the
  scale can't be asked for those.
- **Web, MQTT in a tab the browser froze:** a recipe, profile or power command can
  run late, once the tab wakes (#1393).

## DE1 firmware updates

- **Reinstalling the build the DE1 already has, then restarting Crema at "Switch
  the DE1 off and on":** after a reconnect Crema can report success without the
  DE1 having been switched off, as the build number is the same either way.
- **Crema closed or updated while it sends the firmware:** the update is lost and
  nothing says so. The DE1 keeps its current firmware; start again.

## Backups, restores and imports

- **A stored `containers` field that isn't a list** is dropped without keeping a
  copy, a failed container save isn't reported, and an edit sheet left open can
  send back an old empty weight (#1015).
- **Android, archive import:** the photo link is set outside the lock, an archive
  with too many entries gets the wrong message, and shared files are removed after
  an hour (#965).
- **Web, the older `localStorage` ledger** can run out of room on a delete (#965).
- **Import keys:** building them loads every full row, so a very large history
  imports slowly (#965).
- **A bare-bag resume** puts back a photo the person removed (#965).
- **Sync:** a record with no timestamp, and a bag updated by an import that keeps
  an old record's time, can be ordered wrongly (#965).
