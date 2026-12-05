# Changelog

All notable changes to Crema are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and Crema aims to follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- **The "This cup" chip** — Brew's header names this cup's one-off changes
  ("This cup · 40 g · 94 °C"; "Set yesterday · …" when they're from an
  earlier day). Tap it for a list with ↺ on each value, Reset all and Save,
  each with Undo; an unsaved grind is listed too ("Reset leaves it").
- **What the next cup goes back to** — after a kept shot, Brew's ready card
  says "Back to 36 g · 93 °C for next cup" with Save, and an unsaved grind
  says so with Save.
- **Yield in grams or as a ratio** — the Yield card in Quick Controls (every
  layout) and the profile editor get a `g | 1:x` toggle. In ratio mode the
  yield follows the dose (1:2 at 20 g stops at 40 g) and the card shows the
  grams it works out to. Switching keeps the number. In Quick Controls it
  sets this cup; in the editor, the profile's own mode.
- **Save says where it writes** — "Save to Adaptive v2" for your own profile,
  "Save copy…" for a built-in.
- **Picking another profile says what it cleared** — "Blooming · this cup's
  40 g, 94 °C cleared", with Undo to go back to the profile and the changes.
- **Backup reminder on Android** — once your last backup (a file or a Drive
  copy) is two weeks old and there are newer shots, or you've never backed up
  and your oldest shot is two weeks old, a notice asks for one, with Back up
  and Dismiss (it stays away for another two weeks, and until there are newer
  shots). The same rule as the web's reminder, now decided in one place.
- **Scheduled wake and sleep** — Settings → Machine → Machine sleep gets a
  schedule: wake times on the days you pick, sleep times, and "Sleep after
  the last shot". On a classic DE1 every wake that woke the machine ends in
  sleep: 30 min after its last use (using the machine or touching Crema), or
  after the wake if it isn't used, and 2 h after it at most, both set per
  wake. A machine busy at that time (a shot, a descale) sleeps once it's
  done; putting it to sleep yourself ends the rule. It works while Crema is open
  or, on Android, kept connected in the background while plugged in; on the
  web only while the tab is open. A wake uses the machine's scheduled
  wake (SchedIdle) on firmware 1293 and later. On a remote it reads "Set on
  the machine's device". A Bengle also gets the
  wake times as its own firmware wake windows, so it wakes with Crema closed
  and stays awake for the window; its sleep times still apply.
  A wake never changes the selected profile. A backup carries the schedule.
  Android and web.
- **Weight estimate without a scale** — with no scale connected, the WEIGHT
  readout shows the cup weight estimated from the machine's flow, marked as an
  estimate ("≈ 36.0 g est."): the water that reached the puck, less what the
  puck and group hold back (0.95 × dose + 6 g, Decenza's model). The shot's
  history row keeps it apart from the yield ("≈36.0g est."), and it is never
  uploaded as the shot's weight. A new switch, "Stop on estimated weight
  without a scale" in Settings → Shot behaviour, off by default, stops the
  shot at the weight target on the estimate; the volume limit then follows
  "Volume stop with scale". Espresso profiles only: the machine's flow reads
  poorly at the low resistance of a pour-over. A backup carries the switch.
  Android and web.
- **Shower screen and burr reminders** — two more rows in Settings → Water →
  Maintenance, with the same Mark done and armed switch as the filter and
  descale. The shower screen and group gasket are due after 100 shots or 30
  days, whichever comes first. Each grinder in your library counts the coffee
  ground through it (the doses of the shots recorded with it) and its burrs are
  due after 450 kg, set per grinder. Brew's maintenance card adds "Shower
  screen due" and "Burrs due". Counting starts with this version; a backup
  carries the counters. Android and web.
- **Send logs to Decent support** — a new row under Settings → Diagnostics
  uploads the app's recent log to your linked Decent account, in the shape
  de1app's App Log Upload plugin sends, so Decent support can see what the
  machine did. It shows what will go (the account, the DE1 serial, how many
  lines and how big) and sends only when you confirm; the row then says how
  it went. Never in the background. On Android the log is what Copy
  diagnostics gives; on web, this session's event log. Android and web.

### Changed

- **Changes on Brew now last for one cup; Save keeps them.** A dose, yield,
  temperature or pre-infusion change applies to the next cup and is kept
  through a reload or the machine sleeping, until a shot finishes, you
  pick another profile, or you Reset. Every number on Brew and the Scale screen's dose target are the
  same value, worked out in one place. With no profile, Brew starts from
  Settings › Brew defaults. On Android a change now sends only the value you
  changed, so a dose change on a ratio profile (1:2 at 18 g → 20 g) stops at
  40 g instead of the old 36 g, and a temperature change no longer turns
  the yield into fixed grams. Saving a ratio profile keeps its stored grams
  current.
- **The web reconnects your machine at launch even after a Disconnect** — a
  remembered DE1, scale or grinder now reconnects when Crema starts, as it
  does on Android, even if you disconnected it last time. Disconnect still
  holds for the rest of that session: nothing reconnects on its own until you
  tap Connect. Forget is how to stop the next launch reconnecting.
- **New bags start the same way everywhere** — Beans › New, the web's Quick
  add and Android's Add all start a bag at 250 g, tracked (so shots count it
  down and an emptied bag asks to be archived), with the roast date left
  blank. Quick add still makes the new bag the active one, now says so
  ("Added and made active", with Undo back to the bag you had), and no longer
  pins it to the favourites strip. Android and web.
- **Machines that start only from the group head** — on a DE1 whose group
  head controller is required (it ignores app starts by design), Brew no
  longer offers Coffee, Steam, Water and Flush: it shows "Press **Espresso**
  on the group head" (and Steam, Water, Flush) where Start was, pulsing when a
  press will work and saying why not while the machine heats or sleeps. Crema
  sends no start there, a scale button doesn't either, and the post-steam
  purge is skipped. Until the machine's group head setting is read on
  connect, Brew says "Checking the machine…" and Crema asks again until it
  knows. Stop always works, and shots started at
  the group head are followed as before. An app steam, hot water or flush the
  machine doesn't begin within 5 s now says "Didn't start · press it on the
  machine", with Try again. Android and web.
- **Visualizer "Auto-sync" is gone from the web** — the switch under
  Settings › Visualizer › Sync turned nothing off: background pushes follow
  each list's sync direction, as on Android. Set a direction to Pull or Off to
  stop pushing. "Sync now" and Upload are unchanged. A backup or saved setting
  that still carries it restores as before, the old value ignored.
- **The profile library sorts and filters the same way on both apps** —
  Profiles opens on Recent (the profile you loaded last first) on Android too,
  with the same sort keys as the web (Recent, Name, Dose, Roast, Beverage,
  Author) and the same chips: All / Pinned / Hidden, a roast, a beverage type
  or a tag. Search looks at the name, notes, tags and author on both. Every
  Brew profile picker lists the loaded profile, then pinned ones, then the
  rest, so a pinned profile you haven't used lately is in the web's phone
  dropdown again. Android and web.
- **"Keep screen on" means the same on both shells** — Settings → Display's
  "Keep screen on during a shot" holds the display awake while a shot, steam,
  hot water or a flush runs. On Android it used to hold the screen the whole
  time Crema was open; on the web it held it only during a shot. A live
  guided brew, a firmware update and (on Android) the screensaver still hold
  the screen whatever the setting. Android and web.
- **A profile changes only when you load it, and never mid-shot** — while a
  shot or a guided brew runs, Profiles › Load on Brew and History › Load
  profile only say "Finish the current shot first" (or brew) and change
  nothing, as Brew's picker does; a bag picked as active from Beans or its
  editor keeps its linked profile back, with the notice, as Brew does.
  Saving in the profile editor loads the profile only when you opened it from
  Brew; a save from Profiles keeps the loaded one and offers "Load now". A
  Quick Controls "Save as new…" copy made during a shot or a brew is saved
  but not loaded, with "Load now". Android and web.

### Fixed

- **Imported JSON profiles get the same drink type as a `.tcl` would** — a
  v2 JSON profile (de1app, Decenza, Visualizer) now reads `filter`, `tea` and
  `tea_portafilter` as Pourover and `descale` as Cleaning, through the same
  alias map as `.tcl` import, where it used to call them Espresso. A JSON
  profile with no drink type takes one from its title: clean, flush or descale
  is Cleaning, calibrat… is Calibrate, tea, filter, pour over or V60 is
  Pourover, anything else Espresso. A given type always wins, and profiles
  already in your library keep theirs. (#660)
- **History search gives the same results before the index is ready** —
  while the history index is still loading (or after it failed), searching
  History now follows the same rules as once it's ready: at least 3
  characters, accents and case ignored ("cafe" finds "Café"), each field on
  its own, and a shot's tags (its own, or its bag's) included. Before, the
  results changed when the index caught up, differently on each app. The
  "Type at least 3 letters" hint shows either way. Android and web.
- **"Delete on Visualizer too" follows your sync settings on Android** —
  deleting a shot offers to delete its Visualizer copy only when Shots sync
  pushes (Backup or Two-way) and uploads aren't held for an account change, as
  on the web. With Shots set to Pull, or an account change unanswered, Crema no
  longer deletes anything on the account. Both apps now read one rule.
- **A deleted shot stays deleted when you import the same file again** —
  importing a Beanconqueror or Crema library export a second time no longer
  brings back shots you deleted since. Each delete is remembered on this
  device (its time and bag, the newest 5,000), and Erase all data forgets
  them. Backups don't carry the list yet. Android and web.
- **The empty-bag question waits out a run on the web** — when a shot empties
  a bag, "Archive this bag?" no longer vanishes if a shot starts from the
  machine's button while it's open: it waits while a shot, steam, hot water or
  a flush runs and comes back once the machine is free. Taps in its first
  0.6 s are ignored, so a finger still on the screen can't archive the bag.
  Android already worked this way; both now read one rule.
- **"Start from this shot" never changes Settings** — History › a shot ›
  "Start from this shot" (and Brew's dial-in card) now restores the same
  things on Android and web, from one plan in the core: the bag, grinder and
  profile (each while it still exists), the grind, and the dose, yield, brew
  temperature and pre-infusion as next-shot values. On web it used to flip
  Settings › stop-on-weight and auto-tare for every later shot; on Android it
  skipped the grinder, the pre-infusion, and the temperature when the shot had
  no dose. A shot whose stop-on-weight or auto-tare differs now says so in the
  message and leaves Settings alone, and a bag, grinder or profile that is gone
  is named. While a shot runs or starts, or a guided brew runs, it applies
  nothing and shows the lock's note, as Brew's picker does. Android and web.
- **Bean library exports and imports (web)** — Beans › Export now says what
  each file holds: "Crema library (.zip)" carries bags, roasters and photos
  (the label used to promise shots and say photos stay behind), and
  "Beanconqueror (.zip)" carries bags, roasters, every brew and the photos,
  including those of bags added in Crema. Import refuses a damaged or
  incomplete file whole (a cut-short library, a missing Beanconqueror chunk)
  instead of importing part of it; reads the photos inside Crema's own
  Beanconqueror zip; and importing the same Beanconqueror file again no longer
  replaces bags you edited, brings back bags or shots you deleted, or doubles
  shots that came back from Beanconqueror without their milliseconds. A bag
  already in Crema no longer takes updates from a Beanconqueror file: its
  record time there is when it was created. The rules are the core's, ready
  for Android (#612, #613).
- **Bean library exports and imports on Android** — Beans › Export writes the
  same two files as web, from the same core plans: "Crema library (.zip)"
  with bags, roasters and photos (it was a `.crema.jsonl` without photos), and
  "Beanconqueror (.zip)" with bags, roasters, every brew and the photos (it
  had no brews and no photos). Import reads web's `.crema.zip` with its
  photos, refuses a damaged or incomplete file whole, and adds only what isn't
  here yet, as on web. Sharing a shot or a profile now sends a file, not text
  in the share intent, so a long shot no longer fails to share (#612, #613).
- **A BOOKOO Mini in Auto no longer starts its own timer on every tare** —
  Crema sent "tare and start" after every tare, which in Auto starts the
  scale's extraction on an empty cup. Now a Mini in Auto gets a plain tare,
  and "tare and start" only when that tare didn't zero the scale (firmware
  1.4.2 and later). An Ultra gets it only right after it reported its
  automatic run stopped. The scale's timer is stopped before each reset (the
  scale ignored the reset while it ran), and if it doesn't start with the
  shot Crema restarts it once and notes it in the event log (#654). Android
  and web.
- **The steam clock counts only flowing steam** — the Brew steam timers
  counted the whole steam session, warm-up and puff included. They now count
  only while steam flows (the machine's Steaming and Pouring stages, as
  Decenza does), so the clock reads 0.0 s until steam flows and holds through
  a pause or the puff. The event log gives the steaming time (#655). Android
  and web.
- **Steam eco mode says what it does** — the setting's text described a
  gentler steam profile. Eco mode lowers the idle steam heater to 136 °C
  (277 °F) after 10 minutes without steaming; steaming or using Crema brings
  it back to your steam temperature (#655). Android and web.

## [0.13.0] — 2026-11-27

• The grinder in Devices and the rail, opt-in (beta).
• A damaged shot history log is kept aside, and damaged pairing keys point to Reset pairing key.

### Added

- **The grinder in Devices and the rail** — an opt-in switch, "Show in
  Devices and the rail", in Devices → Grinder beside the connected-grinder
  card. It shows only when one of your grinders connects over Bluetooth, and
  it's off by default. Turned on, the Devices sheet gets a Grinder row (Beta)
  beside Machine and Scale: its name, a status dot, the grind while it's
  connected ("Connected · Grind 2.4"), and Connect (Pair on web), Retry now or
  Disconnect. The rail on tablet and web gets a Grinder dot under Scale: green
  when connected, amber while connecting or reconnecting, grey when off, with
  the same Disconnect menu as the DE1 and scale. A backup carries the switch.
  Android and web.

### Fixed

- **Restore Replace asks you to type ERASE on the web too** — on the web,
  Replace ran on one click; now, after you choose Replace, it asks you to type
  ERASE first, as Android does. The core restore plan decides how much to ask,
  so both apps ask the same way. Both offer a backup first: to Google Drive
  when it's connected, else to a file (Android used to offer only Drive)
  (#608). Android and web.
- **A damaged shot history log, damaged pairing keys and old damaged
  recordings** — follow-ups to #576. When a hard kill damages the shot
  history's write-ahead log, SQLite throws its contents away, and shots saved
  only there used to go without a word. The damaged log is now copied aside
  first, never moved or deleted, and the app says so once. Each saved shot is
  also moved into the main history file right away, so a damaged log has
  nothing left to lose. A pairing keys file that's damaged used to say
  "Restart Crema to try again", which never helped; it now says the keys are
  damaged and points to Reset pairing key, which means every paired device has
  to pair again. A keys file that just couldn't be read still says restart.
  Damaged replay recordings kept aside are now limited to the newest three,
  like other kept-aside files (#578). Android.

## [0.12.1] — 2026-11-26

• A damaged storage file no longer stops the app starting.

### Fixed

- **A damaged storage file no longer stops the app starting** — a hub
  replaying a recorded session as its DE1 crashed on every start when the
  newest recording had been left zero-filled or cut short by a hard kill, and
  only a reinstall (which wipes all data) got past it. The damaged recording
  is now kept aside, never deleted, the next one plays (or the hub uses live
  Bluetooth), and the app says so once. A damaged learned drip model is kept
  aside too instead of being saved over. Every other file read at start was
  checked and already starts with the damaged file set aside or restored from
  its backup (#576). Android.

## [0.12.0] — 2026-11-25

• Manual mode on Brew: pick a recipe in the profile picker and Brew guides the pour step by step.
• Your grinders, each with its own grind scale, and a grind saved per bag and grinder.
• BOOKOO Motto 80 grinder over Bluetooth (beta).
• BOOKOO Ultra: the dose for ratio mode, and a Filter removed auto-stop.
• Google Drive sign-in through Google Play.
• Fixes to the weight stop, de1app imports, firmware updates and more.

### Added

- **Manual mode on Brew** — Brew's profile picker has two sections, Espresso
  profiles and Manual recipes. Pick a recipe and Brew becomes the guided brew:
  the steps (bloom, pours, waits, drawdown) with a big clock, live weight
  against each step's target when a scale is connected, and cues; Coffee
  becomes Start brew. Pick a profile to go back to Espresso. Brew reopens in
  the mode you left, and "All recipes →" opens the recipe library. Guided
  brews used to start from the Scale tab. Android and web.
- **Your grinders, each with its own grind scale** — Devices → Grinder lists
  the grinders you own. Add one from a catalogue of popular espresso and
  filter grinders (the maker's range where it publishes one, else a typical
  range to check against your dial) or set your own lowest, highest, step and
  unit. Brew's grind follows the grinder in use, each bag remembers a grind
  per grinder, and picking a bag sets it. Your grinder setting and bag grinds
  move over on their own (#488). Android and web.
- **Scale and Grinder in the side rail** — where there's room, Devices splits
  into Scale and Grinder. Android and web.
- **Brew status card and temporary messages** — a machine error, a reason a
  shot can't start or maintenance due shows as a card on Brew at rest; short
  messages show as a slim strip with one action and a countdown line. Android
  and web.
- **A backup reminder on the web** — the web keeps shots only in this
  browser, so when the last backup is two weeks old and there are newer shots,
  History's storage strip suggests backing up. Dismiss puts it off for two
  weeks (#487).
- **Connected grinders (beta)** — Devices → Grinder connects a
  BOOKOO Motto 80 over Bluetooth and shows it live: burr gap, speed, feeder, state, humidity, lifetime grinds, firmware,
  and the last grind. It links to the grinder in your list, or offers to add
  it, reconnects on its own, and pauses during a DE1 firmware update. If it
  can't be found or doesn't answer, it says to close the BOOKOO app first.
  Nothing is written to the grinder (#488). Android and web.
- **Brew follows the connected grinder (beta)** — with a Motto 80
  linked to the grinder in use, Brew's grind follows its collar ("480 μm ·
  from grinder") and each shot records the grind before it, with its speed.
  Pause following for the session from Brew's grinder menu; another grinder
  in use gets a "Use Motto 80" suggestion, never a switch. A bag pick says
  "set the collar to 480 μm" instead of changing the grind. History shows
  "From Motto 80 · 700 rpm …" and "Edited (grinder said 480)", and the shot
  editor has an RPM field for variable-speed grinders. Visualizer gets the
  speed on the grind, "480 700rpm" (#488). Android and web.
- **Remotes see the hub's grinder (beta, Android)** — a remote's Brew shows
  "480 μm · from Motto 80 on ‹hub›" while the hub follows its grinder, and its
  grind dial is locked: the hub refuses a remote's grind change then, saying
  "The grind follows Motto 80 on ‹hub›", instead of the collar quietly putting
  its value back. Remotes get a summary only, never the grinder's serial or
  Wi-Fi name (#488).
- **Google Drive sign-in through Google Play services (Android, `-play`)** —
  the `-play` APK, the Play listing and nightlies sign in to Google Drive
  with Google Play services' own account picker, no browser hop and no
  refresh token on the phone; the daily backup gets its token from them too.
  Where they don't work it opens the browser sign-in at once, and keeps to
  it; Settings → Google Drive also offers "Sign in with the browser
  instead". A Drive connection you already have keeps working as it is
  until you next sign in. `-foss` signs in through the browser as before
  (#336).
- **The dose goes to a BOOKOO Ultra for ratio mode** — on firmware 3.2.4 or
  later, Crema sends the Ultra the shot's dose (the Quick Controls dose, else
  the profile's) when it connects and whenever the dose changes, so the
  scale's ratio mode divides by the right weight. A profile picked mid-shot
  sends its dose when the shot ends. The Mini and older Ultra firmware are
  left alone. Android and web.
- **"Filter removed" auto-stop on a BOOKOO Ultra with firmware 4** — the
  per-mode auto-stop settings for timing and ratio mode now offer Flow stops,
  Filter removed (a pour-over dripper lifted off) or Cup removed. The Mini and
  older Ultra firmware have no such condition and keep their two choices.
  Android and web.

### Changed

- **Connected grinders need no setting** — the Motto 80 is a normal feature
  now: the Settings → Connected grinders switch (Settings → Advanced → Beta on
  the web) is gone, and Devices → Grinder always offers Connect. Crema still
  connects only a grinder you picked or paired. It stays marked Beta, as it
  hasn't been tested on a real grinder yet; a debug capture from one helps.
  Android and web.
- **A shot records the grinder in use, not the bag's** — a new shot is
  stamped with the grinder you brew on (today the Settings grinder), even
  when its bag names another one. The bag's grinder and grind stay stored,
  and come along in exports and backups as before. Groundwork for picking
  a grinder on Brew, with a grind scale per grinder (#488). Android and web.
- **Two Android APKs: `-foss` and `-play`** — each release now ships
  `crema-<version>-foss.apk`, with no Google code, for F-Droid and
  IzzyOnDroid, and `crema-<version>-play.apk`. Both are the same app with the
  same signature, so either installs over the other and keeps your data. The
  release APK was `crema-<version>-release.apk`: an Obtainium APK filter
  that matches it needs to become `-(foss|play)\.apk$` (#336).

### Fixed

- **A weight stop with auto-tare off no longer ends early after a scale
  dropout** — with auto-tare off, a load that landed while the scale's reading
  dropped out as the shot began (a spoon, a hand on the cup) counted as coffee,
  and the shot stopped that many grams early. It now moves the zero, as a load
  before the shot does. A scale whose first reading comes in more than 5 g
  heavy before flow refuses the weight stop ("scale not tared"). Web, tablet
  and phone.
- **A shot records what Brew had when it started** — the bag, profile,
  grinder and grind are taken when the shot starts, so changing one mid-shot
  or before the save no longer changes the shot. Only the device that records
  the shot debits the bag; a remote no longer debits its copy (#488). Android
  and web.
- **BOOKOO scales follow BOOKOO's published protocol** — Crema now tells the
  Mini from the Ultra by the firmware the scale reports. The auto-stop setting
  uses the format the firmware takes, so on an Ultra with firmware 4 it no
  longer sets the wrong condition, and there it is set separately for timing
  and ratio mode. It stays hidden until the firmware is known. The Flow /
  Timer / Auto display-mode selector is the Mini's, so an Ultra no longer gets
  it. In the scale's own automatic mode, Crema picks the tare commands that
  land in each documented state: after an automatic run, where the plain tare
  is ignored, it adds BOOKOO's "tare and start", which newer firmware takes
  there. On firmware that supports it, Crema keeps the scale awake while the
  DE1 is connected and awake, and can power it off. Device flow keeps its
  sign, and an Ultra no longer shows a stand-in auto-stop value.
- **The web's scale auto-stop setting says what it does** — on a Mini or an
  Ultra with firmware 3.1.2 or earlier, the web's Scale page showed an
  "Auto-stop on flow drop" toggle whose "on" set *cup removed*. It's now an
  "Auto-stop" choice of Flow stops / Cup removed, like the per-mode rows.

- **de1app shot imports keep their profile and frames** — a `.shot` file
  from de1app's history now brings in the profile it was pulled with, steps
  and all, where it used to bring only the profile's name. Its samples get
  their profile frames back, so the chart shows where each step began; before,
  every imported de1app shot, `.shot` or v2 JSON, sat in frame 0. A file that
  lacks one target series (a v2 file from another app with no flow target,
  say) now imports its telemetry instead of none, and a dose, yield, TDS or
  EY that de1app saved as 0 because nobody entered it now imports as blank,
  not 0. Android and web.
- **Reset machine settings keeps your flow calibration** — Settings →
  Advanced → Reset machine settings to factory wrote 1.0 to the flow
  calibration, erasing a calibration the machine can't restore. It now resets
  the other 7 settings and leaves the calibration alone; Calibration → Flow
  still resets it on purpose. Web.
- **A quick group rinse is no longer saved as a shot** — a short pull now
  counts as aborted when it weighs under a third of its stop weight, not just
  under 5 g, so a 1.5 s rinse that drips 6 g onto the scale against a 32 g
  target is discarded, with the usual Undo. The stop weight is the one in
  force when the shot ends, so a target lowered mid-shot counts; with no
  weight target the 5 g rule stands. Web, tablet and phone.
- **A steam rinse stays a rinse on DE1 firmware 1359** — that build answers
  Crema's steam rinse as steam, so Crema opened a steam session, could report
  a steam clog, and with the post-steam purge on flushed the group afterwards.
  A rinse Crema asked for is now a rinse whatever the machine calls it; steam
  from the group head is still steam. Web, tablet and phone.
- **Hot water right after a shot no longer adds to the shot's weight** — hot
  water or a flush started in the few seconds Crema waits for the last drips
  now ends that wait first, so the water is never counted as coffee. Web,
  tablet and phone.
- **"Refill stopped" instead of "Refill"** — the machine status said "Refill"
  when the DE1 reports that its refill kit gave up refilling; it now says
  "Refill stopped", and a firmware update blocked by it says so. Web, tablet
  and phone.
- **DE1 firmware 1359 is recognised** — the build Decent made for the Decenza
  app showed as "newer than Crema knows"; Settings → Machine now calls it a
  Decenza build, not on Decent's channels. Web, tablet and phone.
- **The scale steps aside during a firmware update** — while a DE1 firmware
  update runs (15–25 minutes), Crema now drops the scale's Bluetooth link and
  stops scanning for it and reconnecting to it, so the scale's weight stream
  doesn't share the radio with the update. Connecting the scale meanwhile waits
  for the update. The scale reconnects when the update ends, whether it
  succeeded, failed or was cancelled, and after Crema restarts in the middle
  of one. Android and web. (Decenza 270b89df)
- **A slow upload can't sign out a newer Decent login** — if you signed in to
  Decent again while a shot upload was still on its way, and the old login's
  request then came back refused, Crema asked you to sign in again although the
  new login was fine. Now only a refusal for the login that is still linked
  does that; the shot goes again with the new login. Android and web. (decaid
  e6a440e1)

## [0.11.0] — 2026-11-19

### Added

- **No limit on shot history** — History now keeps every shot, where it used
  to keep the newest 300, and nothing is removed on its own. A backdated brew,
  an import, a restore and a Visualizer pull keep every shot too. Crema watches
  the space instead: on Android, under 500 MB free brings one notice with Back
  up and Free up space, and under 100 MB a lasting banner; on the web they come
  at 80% and 95% of the browser's storage. **Free up space**, in Settings →
  Storage and backups and on those notices, deletes shots older than a point
  you choose (6 months to 5 years back on Android, any date on the web). It
  offers a backup first and deletes nothing if that backup doesn't finish,
  then says how many shots go and about how much space they free, and asks.
  Pinned shots stay, and so do shots with an upload or edit still on its way
  to Visualizer; on Android, so does any shot the backup couldn't hold whole.
  It never touches Visualizer's copies or a bag's weight. If the disk is full
  when a shot finishes, the shot is held and a lasting banner offers Free up
  space and Download (Share this shot on Android); it saves once there's room.
  On the web, past 5,000 shots, Settings says History may be slower. Android
  and web. (#310)
- **Pour averages in shot detail** — a shot's detail now shows its average
  pressure, flow and head temperature over the pour, from first flow to the
  end of flow, beside the peaks. The preheat is left out, so the numbers aren't
  pulled toward zero, and a pause inside the pour counts for its length. They
  are worked out when you open the shot, so old shots show them too; a shot
  with no recorded telemetry shows nothing. Android and web.
- **Pin a shot** — pin a shot from its detail to keep it safe: its raw
  Bluetooth capture stays whatever the limit, and Free up space and every
  other cleanup skip it. A small mark shows on the row, History has a Pinned
  filter, and deleting a pinned shot says so. Pins move with backups, and
  between the apps. Android and web.
- **Storage and backups settings** — choose how many raw captures to keep (Off,
  10, 50, 100, 300 or All; on Android these are Bluetooth sessions), and see the
  storage used, your pinned shots and the last backup, and Free up space. On
  Android you also choose how many automatic Google Drive copies to keep (1,
  3, 5 or 10), daily or weekly backups, and Wi-Fi only, and an automatic backup
  with nothing new in it no longer uploads. Lowering a limit says what it will delete first.
  Existing installs keep today's limits; new ones keep 50 captures and 3 Drive
  copies. Android's 14-day limit on captures is gone. Android and web.
- **Pick any Drive backup to restore** — Restore from Drive now lists every
  backup in your Drive, manual or daily, from any device, newest first, with its
  date and device and, for daily backups, its shot and curve counts. Pick one,
  then Merge or Replace. Android gains Replace from Drive here, behind Type
  ERASE. This replaces Restore latest, which could only reach the newest copy.
  Merge, from Drive or a file, now keeps your settings, maintenance counters
  and Visualizer preferences as they are: only Replace takes the backup's.
  Android and web.
- **Pick a brew's date and time, and change it later** — Log brew on Android
  now has a When field with a date and time picker in place of "Logged N min
  ago", defaulting to now, as on the web. Both apps can change the date of a
  manually logged brew from its detail; machine shots and guided sessions keep
  theirs. A date in the future is refused. Tablet, phone and web.
- **Scale flow on the History chart** — a shot with scale data now draws a thin
  Scale flow line beside the machine's flow, and the legends name it. The line
  stays off Brew's small Last shot chart. Android's tablet History chart gains a
  legend, and the legends list only what the chart draws, so the web's wide
  legend no longer names scale flow as "Flow" or a water temperature line it
  never drew, and a shot with no scale has no scale entries. Android and web.
- **Touch the History chart to read values** — a readout bar above the chart
  shows the time and one coloured value per line, in your units, with its space
  reserved so nothing moves. On the chart, a sideways drag scrubs, a tap still
  expands and vertical scrolling still works; on the expanded chart, a tap or
  drag scrubs. Android's expanded History chart now closes from an X in the bar
  or system Back, not a tap. On the web, a tap on the wide chart now expands it
  too. Android and web.
- **Phone layout for the web app** — at 600 px and below the side rail gives
  way to a bottom tab bar (Brew, Scale, Profiles, Beans, History, as on
  Android) and a top bar with the Crema mark, the screen's title and its
  actions, including a Devices sheet for the DE1 and scale. History opens a
  shot on its own screen, and Settings is a section list with a screen per
  section; system Back returns to the list, at the place you left. The tab bar
  hides on the profile, bean and roaster editors. Nothing changes above 600 px.
  Web.
- **Android's Brew screen on the web at phone width** — one profile + bean
  strip with its swap dropdown, a Ready card with the targets and the plan
  curve, Android's Last-shot and Where-you-left-off cards, and the group,
  steam, tank and scale row. The mode chips show their target under the label
  (`148° · 12s`, `105ml · 80°`, `4s purge`) and a live counter while running,
  and a shot shows the timer, yield bar and four channel cards over the chart.
  Quick Controls has Android's Dial-in, Chart and Shot tabs, and ⋯ opens a
  bottom sheet with Edit profile, the library and Sleep. Web.
- **Android's other screens on the web at phone width** — History, Profiles,
  Beans, Scale and Settings follow the Android phone app at 600 px and below:
  top-bar actions in place of page toolbars, filter chips with the sort at
  their end, search pills, and floating Log brew and New buttons. History has
  the six tiles, rows grouped by day, and Android's shot detail with a ⋮ sheet.
  Profile and bean cards carry their badge, star, primary action, edit and ⋮.
  Beans has Bags / Roasters tabs, and a bag opens on its own screen. Scale leads
  with the readout and Connect scale. Settings opens on the machine card, with
  section screens like Android's. On a pushed screen, the editors included, the
  back bar replaces the top bar. Bluetooth stays on Brew's bar, as on Android;
  from any other tab, the gear leads to the machine card and Connect. Nothing
  changes above 600 px. Web.
- **One bean picker, with search, everywhere a bag is chosen** — changing a
  shot's bean and Log brew now share one picker on Android, phone and tablet,
  and its search finds a bag by origin, process or notes and survives a typo,
  as the Beans page's does. An **Include archived** toggle, off by default,
  adds finished bags, and an archived bag a shot already uses still shows as
  its current one. On Android the phone's dropdown and Log brew's menu become
  this dialog. Guided Brew's picker has no toggle, because a guided session
  replaces an archived bag with the active one. Android, web.
- **Pickers list bags in the same order in both apps** — the current bag, then
  favourites, then the rest oldest first, decided in the core. Web's picker
  used to put the most recently edited bag first, and Android's oldest-first
  order could shift for bags that arrived by sync or import. Android, web.
- **Today and 7 days on web History** — the range now offers All time, 30 days,
  7 days and Today, in both layouts, with Android's labels and day boundaries:
  Today starts at local midnight, 7 and 30 days are rolling. Web.
- **An empty bag now says so on Brew** — while the active bag is at 0 g, Brew
  shows a banner with Switch bag, which opens the bean picker. It never holds up
  a shot, steps aside while one runs, and stays away from a bag with no tracked
  weight. On a remote it follows the hub's bag. The one rule for untracked, ok,
  low and empty now lives in the core, so web's "reorder?" hint counts in the
  bag's own doses rather than a fixed 18 g. Android and web.
- **Android asks what to do with an emptied bag** — the shot that empties a bag
  offers to archive it, which also drops it as the active bag, and then to rate
  it if it has no rating, as web does. Android.

### Changed

- **Shot history moves to its own database** — after updating, both apps move
  your shot history into a SQLite database, `history.db`, check every shot and
  curve against the original, and only then use it. Android does it in one
  launch. The web first copies your history from browser storage into a
  database of its own, and moves it to `history.db` at the next launch. The
  old copies stay where they were, untouched, and there's nothing for you to
  do. Saves now write only the shots that changed. If a move can't finish,
  Crema keeps using the history where it is, tries again at the next launches
  and then once a day, and Settings → Storage and backups says so; until the
  first move lands, that's the old storage with its 300-shot limit. If the
  database ever goes missing, a banner offers each way back, the day's copy of
  your history, the old copy or starting empty, and nothing happens without
  your choice. On the web, Settings shows where the history is kept and
  whether the browser has promised not to clear Crema's data, and other open
  tabs see each saved shot at once. Erase all data and the web's factory reset
  remove the new database too. Android and web. (#310)
- **History opens quickly however long it gets** — at launch History reads only
  each shot's row, and a shot's curve loads when you open it, so a long history
  doesn't slow the start. A row's small chart draws from a summary kept with
  it. The list holds only the rows near the screen, read a page at a time,
  with a placeholder row until its page lands, and filters, sort and stats stay
  quick at thousands of shots. A shot's chart shows a placeholder while its
  curve loads, and says so if it can't be read. Compare, uploads, exports and
  backups read each shot whole, so none goes out without its curve. A star or
  a note redraws only its own row. Android and web. (#310)
- **Live shot cards grouped by channel** — the Flow card shows the machine's
  flow with the volume poured, and the Weight card the scale's weight with its
  flow in g/s, each in the chart's colours. The two flows used to share a card.
  Android and web.
- **Android restores read a backup a piece at a time** — a backup from a file
  or Google Drive is copied to the app's cache and read in small pieces, not
  loaded whole, so a large one restores without running out of memory: up to
  2 GB, where the limit was 200 MB. Every part of the zip is checked against
  its checksum, and a damaged or cut-off file is refused before anything
  changes. A record over 16 MB counts as a damaged line. As on the web, a zip
  is read through its central directory, so a photo whose name is damaged in
  one place is refused rather than put on another bean, and a zip with damaged
  first bytes is refused as a damaged zip; a backup file that changes between
  the check and the restore is refused before any write; and picking a second
  backup while a restore's report is open no longer deletes the first one's
  photos. Each pick now gets its own copy of the file, so a second pick no
  longer changes the backup the first one's report or restore is reading. A
  backup an older Android build saved over a larger file can end with the old
  file's leftover bytes; it still restores, on Android and now on the web too,
  as the backup that was saved, and only if that backup checks out whole. If
  the device changed under an older pick's restore after a newer pick, the
  newer pick's report stays and the older one ends with "That backup changed
  while restoring; pick it again." The newest pick also wins when an older
  pick finishes reading after a newer pick's report opened: the older one
  ends, and its report no longer replaces the newer one. On Android, "Bring
  them back too" no longer reopens a report that was replaced or dismissed
  meanwhile, and a Google Drive download no longer stays in the cache when
  its restore can't start. (#310, #396, #413, #425)
- **Android backups are built a piece at a time** — the backup is written to a
  temporary file as it's built, rather than held in memory whole, so a large
  history backs up without running the app out of memory. Back up shows how
  far it's got and can be cancelled, leaving nothing behind, and a Drive
  backup uploads straight from the file. (#310)
- **Web backups are built a piece at a time** — the backup file is written as
  it's built, into the browser's own storage where it has one, rather than held
  in memory whole, so a large history backs up without running the tab out of
  memory. Back up shows how far it's got and can be cancelled, leaving nothing
  behind, and a Drive backup uploads straight from the file. (#310)
- **Web restores read a backup a piece at a time** — a backup from a file or
  Google Drive is read in small pieces, not loaded whole, so a large one
  restores without running the tab out of memory: up to 2 GB, where the limit
  was 200 MB. Every part of the zip is checked against its checksum before
  anything changes, and a damaged or cut-off file is refused with nothing
  written. A record over 16 MB counts as a damaged line, and a backup is never
  written that a restore would refuse: no photo over 100 MB, no more than
  10,000 files. (#310)
- **Restore shows what it will do first (Android)** — as on the web: after you
  pick a backup, from a file or Google Drive, Crema works out what changes. A
  clean Merge runs at once and says what it added; a Merge with warnings, and
  every Replace, shows the numbers first, and Replace still asks you to type
  ERASE, now with what it will delete in front of you. Merge keeps your
  settings, maintenance counters, Visualizer preferences and every row you
  already have, unless the device is still as a fresh install left it, fills in
  lost curves, and can bring back shots you deleted here. Replace deletes only
  what the backup doesn't have, and refuses a damaged backup or one that would
  empty the device. Each store lands in one write, a restore never runs over a
  shot or a firmware update, a firmware update can't start during one, and a
  restore cut off part-way says so at the next launch. Crema no longer picks an
  active bean for you at launch.
- **Restore shows what it will do first (web)** — after you pick a backup, Crema
  reads it strictly and works out what changes. A clean Merge runs at once and
  then says what it added; a Merge with warnings, and every Replace, shows the
  numbers first, and Replace offers Back up first. Merge now keeps your
  settings, maintenance counters, Visualizer preferences and every bean or shot
  you already have, unless the device is still as a fresh install left it, and
  it fills in curves this device lost. A shot you deleted here stays deleted,
  unless you choose to bring it back. Replace deletes only what the backup
  doesn't have, keeps what an older backup never carried, and refuses a
  damaged backup or one that would empty the device. Shots that a restore
  removes keep their curves for an hour, in case the browser loses the
  restore. A restore interrupted part-way says so at the next launch. Other
  Crema tabs reload once it finishes. Shots a frozen tab kept come back
  without their raw capture and don't resend the webhook.
- **The web app's service worker is built by the official
  `@vite-pwa/sveltekit` again** — no visible change: it starts offline, keeps
  the wasm engines and Google Fonts cached, and still asks before loading an
  update. For maintainers: the SvelteKit 3 fork
  `@katama-labs/vite-pwa-sveltekit` and its npm watch workflow are gone, the
  worker's options live in `withPwa(...)` in `web/vite.config.ts`, and
  `pnpm test:pwa` checks the built worker in Chromium and WebKit (#172).

### Fixed

- **Erasing says what stayed, and takes leftover backup files.** On Android,
  Erase all data always said it erased everything, even when part of the shot
  history couldn't be deleted; it now says how many files stayed, so you can
  run it again. On the web, a backup's temporary file in the browser's private
  storage stayed after a factory reset until the next backup or reload swept
  it; the reset now removes it too. A reset that stopped part-way reloaded as if
  it had worked; the reloaded page now says so. Android and web. (#428)
- **Web History fits large text** — the shot detail's header no longer prints
  its profile and bean over each other at 1280 px wide: the actions move under
  them, and the bean under the profile, when there's no room beside. With the
  text made larger (Android's text scaling), History's rows
  grow to fit instead of cutting off names and notes, and in the side list the
  figures and stars move under the name. The stat tiles, a shot's figure
  tiles and its buttons on a phone wrap onto more rows instead of drawing over
  each other. A long name now ends in "…" on a phone instead of pushing the
  row past the screen. (#423)
- **A spoon set down during preheat no longer stops the shot early** — a spoon
  or a hand that landed on the cup after the tare, just before the pump
  started, was weighed as coffee, and the shot stopped 5 to 7 g short. Crema
  now watches the scale from the tare onward: a load that settles moves the
  zero by its weight, a hand that lifts again leaves the zero where it was, and
  a re-tare that lands takes over from both. A load of 5 g or less still reads
  as coffee. Web, tablet and phone.
- **A scale that drops out mid-shot no longer stops it early** — after a gap in
  the scale's readings, the readings from before it could make the coffee look
  as if it were pouring far faster, so the weight stop came several grams
  early. A hand or spoon on the cup just after the scale came back, or while it
  settled after the tare, could do the same. Crema now starts its flow estimate
  again from a return that doesn't follow the pour, and leaves a short touch out
  of it. Android and web.
- **A new shot starts fresh after lost Bluetooth reports** — when the link
  dropped, or the machine's reports between two pours went missing, Crema could
  take the next shot for the last one, carry on its poured volume, stop clock
  and tare, and stop it early. A pour heard going back to an earlier step of the
  profile is now a new shot, and a stop Crema owes the machine still goes out.
  Android and web.
- **The weight stop follows the yield on screen** — dialling the yield, then
  tapping Reset or picking another profile, used to leave the web's
  stop-at-weight on the old dial until a reload. The stop now comes from the
  profile and the Quick Controls yield as they stand, and so does the hot-water
  ratio. A profile with no yield of its own now stops at a dialled yield on both
  apps; the web used to turn the yield dot off for it. The dot now turns back on
  for each new profile, and on a remote, the hub's profile sets the stop
  targets shown. Both apps also stop waking the core in a tight loop while a
  profile upload runs or waits for the machine. Android and web.
- **A Disconnect or scale drop as a shot ends keeps the shot** — disconnecting
  the DE1 in the few seconds after a shot, while Crema waits for the last drips,
  used to lose the shot, and a scale dropping then saved it with no yield. The
  shot is now saved with the weight seen so far. A Disconnect while the machine
  is pouring asks first: "The machine is pouring. Disconnect, and Crema's stops
  won't run?". On the web, a Disconnect mid-shot no longer leaves that shot's
  bean behind to bill the next shot's bag. Android and web.
- **A remote's scale no longer drops out over and over** — a remote device
  judged the hub's Bluetooth readings against its own clock, but they carried
  the hub's. When the remote had been up a few seconds longer than the hub, its
  scale looked stale on every tick and was detached. Readings now move onto the
  remote's clock as they arrive, keeping their spacing. Android (#319).
- **Running a cut-off restore again keeps its shots' bag debits.** Beans the
  first run added used to count as already on this device, so the second run
  set those shots' debits to zero. Crema now knows the same backup by its date,
  device and app version, from Drive or from a file, and a different backup
  holding the same bean still counts it as yours. Android and web.
- **Two web tabs no longer undo each other's changes.** Each store saved its
  whole copy, so a tab left open put its old copy back over what another tab
  had saved: a bag's debit, a rating, a recipe, a maintenance count. Each tab
  now takes what another tab saves, as it's saved and when the tab comes back
  into view, and a shot recorded in one tab shows in the other with its curve.
  Two edits at the very same moment still go to the later one. The active
  profile stays each tab's own, as it's what that tab's machine runs. (#333)
- **Bean dates show the right day west of Greenwich.** The bean drawer read a
  stored roast, opened, frozen or defrosted day as midnight UTC, so in the
  Americas it showed the day before (a bag roasted on Nov 8 read "Nov 7 · 0d
  ago"). The day is now read as local. Web.
- **Pulls from Visualizer finish on Android too** — a pull walks every page,
  paced under Visualizer's limits, and each shot lands as it arrives, so one
  that stops keeps what it got and the next picks up only what's left. A rate
  limit pauses it, and Settings says until when; it's no longer retried a few
  seconds later. A shot that keeps failing stops holding the pull back after
  three days and is tried once a day. The cursor follows Visualizer's clock, so
  a phone with a wrong clock no longer skips shots. The first sync after this
  update checks your whole account once, and says so. Android.
- **Pulls from Visualizer finish** — a web pull now walks every page, paced
  under Visualizer's limits, instead of quietly stopping. Each shot lands as it
  arrives, so a pull that stops keeps what it got, and the next one picks up
  only what's left. A rate limit pauses the pull and the Sync card says until
  when. A shot that keeps failing stops holding the pull back after three days,
  and is tried once a day. One tab pulls at a time. The first sync after this
  update checks your whole account once, and says so when it starts. Web.
- **Tag edits reach Visualizer without undoing the website's** — on Premium, a
  tag edit now reads the shot's tags on Visualizer first and sends only what you
  added and removed, so a tag added on the website stays and comes back to Crema
  too. Removing a shot's last tag now clears it there as well. A pull only adds
  tags and never overwrites a tag edit still on its way. On a free account the
  edit waits and goes up after an upgrade. If Visualizer still won't keep the
  tags, the sync log says so once. Web.
- **A shot edit sends only what changed** — a rating, note or bean edit no longer
  resends the shot's tags or barista, and a failed edit now tries again from the
  shot as it stands, until it lands. If the shot is gone or refused on
  Visualizer, the sync log says so. Web.
- **A shot edit Visualizer didn't get tries again** — a rating, note, bean,
  grind or barista edit that couldn't reach Visualizer now retries from the shot
  as it stands, until it lands, where it used to wait for the next edit. A
  barista edit no longer resends the rest, and a shot gone or refused on
  Visualizer is reported. A pull now adds the tags from Visualizer and fills a
  missing recipe, and never touches a rating, note or bean. Android.
- **A shot finishing no longer undoes an edit made meanwhile** — a rating or note
  set while a shot assembled, a bag debit during a bean sync and a change while
  an import ran used to be overwritten by a copy read earlier. Each now lands on
  the rows as they stand. Android.
- **Saving a bag keeps its debits** — the bean editor used to write back the
  weight it opened with, undoing any shot pulled since. It now changes only what
  you changed. Android.
- **A bean sync that couldn't push an edit tries again** — a failed write used to
  count as synced, so the edit stayed local until it was edited again. An edit
  made during a sync now pushes on the next one too. Android and web.
- **Android finishes a save it has started** — leaving a screen could drop a
  save still waiting behind another, so the file stayed behind what you saw. A
  save that's been asked for now always lands. Encoding a store also moved off
  the screen's thread, which helps big histories. Android.
- **Drive keeps your fullest backups** — daily backups now carry their shot and
  curve counts in the file name, and each device manages only its own, even two
  of the same model. Past the 10 copies you keep, the newest with the most shots
  and the newest with the most curves always stay, so a bad week can't push out
  your last good copy. That's at most 3 more than the setting. If a backup comes
  out under half the size of your last one, Crema tells you. Pruned copies go to
  Drive's trash, where you can restore them for 30 days. Copies made before this
  update are left alone. Android.
- **A daily backup never holds less than the damage left** — while Android
  couldn't read one of your stores this session, or a restore is running, the
  daily Drive backup waits and Settings says why; it tries again at the next
  launch. When Android finds your bean library, profiles, recipes or settings
  damaged, Drive also keeps the newest daily backup from before the damage, as
  the shot counts can't see those. A backup you start yourself still goes, and says
  what it couldn't include, on Android and the web. New installs now keep 3 daily
  copies; an install that has backed up before keeps its 10. Android.
- **A store Android can't read is left alone** — a passing read error or running
  out of memory while loading used to move a good file aside as damaged. Now
  only a file that doesn't decode is damaged. Anything else leaves it in place
  and refuses saves, and a banner says "Couldn't read your shot history, so
  changes aren't being saved". Try again reads it again, and Set this aside moves
  it with the other kept-aside copies and carries on without it, and you can
  share the file from the app. A set-aside sign-in goes at your next sign-in, so
  old tokens don't linger. Try again reloads what's saved and discards changes
  made since, except shots, which stay. A Visualizer pull waits until history
  can be read. Android also now says when a store came back from its backup, as
  the newest change is gone. Android.
- **A shot deleted during its upload stays deleted** — the delete now waits for
  the upload's id, from the upload finishing or from a pull finding the row, so
  the shot no longer comes back, even if the app is killed mid-upload. The delete
  dialog also offers Visualizer while an upload is under way, and the remote
  copy goes once its id arrives. Android and web.
- **A pull recognises Crema's own uploads** — it matches a remote shot to its
  local row by start time and duration, where it never matched a real upload
  before, so a shot uploaded without its id coming back no longer arrives as a
  duplicate. An upload that may have landed retries and gets the same remote
  shot back, in place of a pull that never found it. Android and web.
- **A remote delete Visualizer refuses says so** — one notice, and the shot stays
  deleted here. Android and web.
- **Opening the app offline no longer disconnects Google Drive** — Drive used to
  sign out on any failed refresh, which ended backups until someone noticed.
  Only Google saying the sign-in is over ends it now. A daily backup with no
  network tries again next launch, and a full Drive or a refused backup stays as
  a line in Settings rather than a notice each day. Android.
- **A sign-in that really ended says so and stays said** — one notice, then a
  Reconnect in Settings until you sign in again, with nothing else lost. Google
  Drive and Visualizer on Android, Visualizer on the web.
- **A token refresh can't undo a sign-out or a sign-in** — one that finishes
  afterwards no longer signs you back in or stores the old account's tokens, and
  two at once on Android no longer sign you out. Android and web.
- **Signing in as a different Visualizer account asks first** — Crema checks
  which account it is before anything syncs. A different one starts the pull
  over and asks before uploading the shots already here; Not now keeps those off
  it, and new shots still upload. Android and web.
- **A store that can't be read is never saved over** — on the web, a storage
  error while reading was treated as an empty store, so the next save replaced
  your data. Now the value stays where it is, a strip says "Couldn't read your
  shot history, so changes aren't being saved", and Try again reloads what's
  saved, waiting if the machine is busy. A row that can't be read, in shots or
  the bean library, is kept in `<key>.skipped` and offered as a saved copy,
  rather than dropped by the next save. If it can't be kept, saves stop instead.
  Web.
- **Android can't save a store before it has loaded** — a save that came before
  a store's load carried defaults, and could replace your data. Every store now
  refuses it, and the first refusal tells you what wasn't saved. This holds when
  a new screen starts in a running app too. Reading the network role at launch
  also goes through the store, so it no longer misses settings caught between
  the two renames of a save. Android.
- **A remote delete no longer stops after three failures** — a Visualizer delete
  that fails for a reason time can fix now waits an hour and tries again, for as
  long as it takes, where it used to stop with no notice. One Visualizer refuses
  still stops, and the shot stays deleted here. Android and web.
- **Only Visualizer's Premium reply reads as Premium** — every refusal used to
  mean "Premium required", and could turn bean sync read-only. A shot on another
  account, a disabled or unconfirmed account and a sign-in without the needed
  access now each say what happened, and the web's backlog upload stops on an
  account problem with that line. Android and web.
- **Visualizer rate-limit waits fit its 10-minute window** — after a rate limit
  an upload tries again after a minute, then waits ten, rather than retrying
  into a window that hasn't passed. Retries also vary a little, so two devices
  don't move in step. Android and web.
- **Shots no longer upload or back up without their telemetry** — on the web a
  queued upload, a Decent retry or a backup could run before a shot's curve had
  loaded, which posted an empty shot to Visualizer and bound the row to it, or
  saved a backup with no curves. They now wait for the curves. A machine shot that
  still has no telemetry is refused on both apps, on Visualizer and Decent, leaves
  the Visualizer upload count, and shows as its own "without telemetry" count. If
  the curves can't be read at all, a downloaded backup says how many it's missing,
  and a Google Drive backup is refused. Android and web.
- **One unreadable row can't block a backup** — on the web, one bad row made the
  whole backup fail, and the note stayed on Building backup for good. Now a shot
  whose profile can't be read is backed up without it, and any other bad row, of
  any kind, is left out alone, and you're told how many. A file left short says
  so in its header, in a new `omittedCount`; a clean backup's bytes don't
  change (#329). If no row of a kind can be read, the backup fails and nothing
  is saved. On Android, a failed section used to go out empty, so a backup with
  no shots could upload and replace a good one: it now fails too. A `NaN` in one
  shot costs that shot, not the backup. One shot that throws no longer stops the
  web's upload queue or catch-up uploads. Android and web.

- **A Visualizer pull no longer removes shots or tags** — at the old 300-shot
  limit a pull used to push out your oldest rows, brew logs and shots that never
  reached Visualizer included; it now keeps every shot. On the web, a pull no
  longer empties a shot's tags on a free account, and remote tags only fill a
  shot that has none. Android and web.
- **A damaged shot history keeps every curve on the web** — when the rows
  couldn't be read, the next load deleted every saved curve and raw capture, so
  the kept-aside rows could never get them back (#325). A curve or capture now
  goes only when its own shot leaves the history, once that save has landed, and
  anything left over stays on disk until Erase all data. A row that comes back
  finds its curve. Web.

- **A damaged shot history keeps every curve on Android** — when `shots.json`
  couldn't be read, the next save deleted every shot's curve, so the rows kept
  aside could never get them back (#325). A curve now goes only when its own
  shot leaves the history, once that save has landed, and anything left over
  stays on disk until Erase all data. A row that comes back finds its curve.
  Android.

- **Finishing a sign-in after the app was killed no longer wipes your Visualizer
  or Google Drive settings** — a redirect landing on a cold start read the saved
  sign-in before it had loaded, then wrote defaults over the file, losing tokens,
  the pull cursor, deleted-shot records and your sharing settings. Everything
  that touches those files now waits for them to load, and a stray or repeated
  redirect changes nothing. A Google Drive redirect after the app was killed now
  completes too. A refused Visualizer sign-in shows the provider's error instead
  of "cancelled". Android.
- **A machine state with a new substate is no longer missed** — when the DE1
  reported a substate this build doesn't know, the whole state report was
  dropped, so a shot could look like it was still running after the machine had
  stopped. The report now counts, the phase on screen holds until the next
  known substate, and the log names the byte once. Android and web.
- **Replace restore keeps your custom profiles on Android** — restoring your own
  backup in Replace mode deleted every custom profile and reported "Restored 0
  profile(s)". They now come back and the report counts them.
- **Moving a shot off a bag gives back only what it took** — each shot now
  records the grams it actually took, and backups keep them. Moving 5 shots off
  an empty bag used to add about 90 g, and a bag with no tracked weight gained
  grams. Shots logged before this credit their dose only while the bag still
  holds grams, up to the bag size. Android and web.
- **A bag's first size fills it on Android** — as on web, so a new bag doesn't
  read as empty the moment it gets a size. Android.
- **Two quick bag changes can't drop the bean library file** — overlapping saves
  could leave only its backup on disk. Android.
- **History stays in date order** — a pulled, restored or backdated row used
  to land at the top of the list on the web, and on Android when imported,
  restored or logged minutes ago. It could then seed the next log as the last
  brew and count among a bag's latest doses. Rows now go in by date, and an
  out-of-order history is put right when it loads. On the web, a shot with no
  date stays at the end. Tablet, phone and web.
- **Web: logged-brew fields fit at phone width** — in Log a brew, When takes a
  full row so the time can be read, and the steppers stay inside their cards.
  The fields stack below 380 px. A logged brew's detail uses two columns, so a
  stepper no longer runs off the row. Nothing changes above 600 px. Web.
- **Archived bags no longer appear in tablet pickers** — the tablet's Change
  bean dialog and Brew bean picker listed archived bags, unlike every other
  picker. Android.
- **A logged brew's row keeps its text** — the method icon took the width of a
  chart in History, which cut off the name and bean. It's now a small bare mark.
  Android and web.
- **Missing web icons are back** — Stop, the chart's enlarge button, the bag
  photo's edit mark, and the icons on Settings, shot detail and bean filter
  buttons were drawn blank. A test now fails on a name the icon map doesn't
  have. Web.
- **History no longer draws the shot detail over the list on tablets** — from
  601 to 1100 px wide the list and the detail stack and the page scrolls, and
  it returns to where you left it. The list is shorter, so a picked shot's
  detail shows below it, and the detail's header no longer overprints itself.
  Web.
- **Overlapping saves can't lose a store** — two saves of one file at once could
  leave only its backup on disk, and a load could delete a save in progress. A
  wipe restore lost its recipes this way on the next launch, and pinned and
  hidden profiles, maintenance and the stop-at-weight model were open to it too.
  Saves now take turns, and in those stores and shot history the newest save
  lands last. Android.

- **Steam eco leaves a heater you turned off alone** — with the steam target at
  0, eco used to heat the steam boiler to its eco temperature. Android and web.
- **A lost pre-shot flush no longer interrupts what the machine is doing** — if
  the flush doesn't begin within 10 s, the start ends with a message. It used to
  wait 30 s and then start the shot anyway, which could end steaming started at
  the group head. Android and web.
- **A step's weight exit waits for fresh telemetry** — with no recent sample
  from the machine, a step could be skipped again after it had already moved on,
  which skipped the next step too. Android and web.

## [0.10.0] — 2026-10-30

### Added

- **Hub mode** — Settings → Multi-device has a Hub mode switch, applied live
  with no restart: on, this device holds the machine and other devices connect
  through it as remotes; off, it disconnects from the machine so another device
  can connect (tap Connect to take it back). A device that wants the machine
  while another device is the hub is told to turn hub mode off there, and can
  connect through that hub instead. A remote shows "Connected through ‹hub›"
  on every screen, and offers Connect directly when its hub is gone or no
  longer holds the machine. Tablet and phone.
- **A remote finds its hub again after the hub restarts** — the hub keeps its
  relay port across restarts, so its remotes simply reconnect. If that port
  was taken and the hub comes back on another port of the same address, a
  remote whose link has been down for 5 seconds reconnects to the new port on
  its own. It never dials another address, and only connects to a hub that
  proves the pairing this device already holds: anything else is refused,
  never paired with, and after three refusals the remote shows "Couldn't
  verify ‹hub›" with Connect directly. When the hub moved to another address,
  pick it again under Other devices. When the hub turns Hub mode off, the
  remote says "‹hub› isn't a hub any more". Tablet and phone.
- **A remote shows its hub's machine and session settings, and keeps its own**
  — steam, hot water and flush, the shot behaviour toggles, the grinder, idle
  sleep, the water refill point, the brew dials, profile and bean come from the
  hub, live; units, theme and the other personal settings stay this device's
  own, so a remote no longer follows the hub's units. The hub's values are
  never saved over this device's settings. A remote changes what it may through
  the hub — the brew dials, grind, stop at weight, auto-tare, profile and bean —
  and each edit shows "Sending to ‹hub›…" until the hub answers. Machine
  settings, including Quick Controls' steam, hot water and flush and the steam
  heater on/off, are read-only on a remote and say "Change on ‹hub›"; a
  view-only remote changes nothing. A value the remote doesn't know yet shows
  "—" ("Waiting for ‹hub›", or "Update Crema on ‹hub› to see this here" with an
  older hub). Tablet and phone.
- **Leaving a hub asks about its settings** — Stop, Connect directly and
  turning Hub mode on, from a remote whose hub's settings differ from this
  device's, ask once: "Use ‹hub›'s" makes the hub's machine and session settings
  this device's own (its custom profile included), "Keep mine" keeps this
  device's. Either way this device then writes its own machine settings to the
  DE1 when it connects. Tablet and phone.
- **Bengle machines receive profiles in their own encoding** — Crema waits for
  the machine model before uploading, and a stop-at-weight target another app
  saved in a Bengle is cleared on connect, even when no upload is needed.
- **The web app notices a DE1 link that has gone silent mid-session** and
  reconnects it, as Android already did.
- **A System theme** that follows the device's light or dark setting. Web.
- **Barista and drinker on each shot** — the History detail has Barista and
  Drinker fields, with the names you've used before offered as you type
  (most recent first). Settings → Brew defaults → Barista fills in the
  barista on every new shot and brew. They export where the formats have
  fields: de1app's `my_name` / `drinker_name` in a `.shot.json` (Visualizer
  reads `my_name` as its barista), Visualizer's `barista` on an edit, and
  decaid's `baristaName` / `drinkerName` on a Decent account upload. Visualizer
  has no drinker field. Importing a `.shot` / `.shot.json` that carries
  `my_name` / `drinker_name` (de1app's, or one Crema exported) reads both
  back. Web, tablet and phone.
- **History's bean filter picks a coffee, not just a bag** — choosing a coffee
  lists every bag of it (same roaster and name, ignoring case and spacing; a
  roaster you merged counts as the one it was merged into). A bean's "See all
  N shots" still opens just that bag, shown as "This bag", and choosing its
  coffee widens to all its bags. Web, tablet and phone.

### Changed

- **Connections between Crema devices are now encrypted.** Pair your devices
  again once: on the hub, open Paired devices ▸ Pair a device; on the phone,
  choose the hub and type the code it shows into the hub. Update every device:
  older versions can't connect. Pairing takes a 6-digit code shown on the phone
  and typed on the hub, which also chooses View and control or View only;
  three wrong codes pause pairing for a minute. After that the devices
  reconnect on their own, and only to each other: a device on the network that
  only claims to be your hub is never trusted. Forget on either device ends the
  pairing at once, and Reset pairing key starts this device over. The keys are
  kept in the Android Keystore and never leave the device in a backup.
  Tablet and phone.
- **The DE1's steam / hot-water settings always hold what Crema has loaded**,
  so the machine's own hot-water button pours the same amount as the app: the
  settings follow the hot-water amount, a scale connecting, going quiet or
  leaving, and the active profile. They are re-sent on every connect, and a
  change made by another app is put back once per connection. While a shot,
  steam, hot water or a flush runs, a steam or hot-water change waits until it
  ends. Web, tablet and phone.
- **The DE1's steam settings flag byte is sent back as the machine reports
  it**, as reaprime does; de1app and Decenza always send 0. Web, tablet and
  phone.
- **The espresso group temperature in the steam / hot-water settings is the
  active profile's**, including a Quick Controls brew-temperature change, as
  de1app and Decenza send it. Web, tablet and phone.
- **Basic pressure profiles limit flow during the forced rise**, and pressure
  steps without a flow limit — cleaning and calibration profiles included — are
  capped at 8 ml/s, matching de1app and Decenza. A profile an earlier version
  already loaded is sent once more after the update so it picks these up. Web,
  tablet and phone.
- **A dead DE1 Bluetooth link is detected in about 10 s** instead of about a
  minute. Web and Android.
- **Steam eco mode waits for 10 minutes without any app activity**, as in
  de1app; touching the app returns steam to its normal temperature.
- **Larger Quick Controls touch targets, all bean filters visible on tablets,
  and animations respect the reduced-motion setting.** Web.
- **Less CPU and battery while the screensaver is up**, and smoother History
  and Profiles lists. Android.
- **The web app no longer ships the PWA plugin's unused registration script.**
- **The web app shell now runs on SvelteKit 3** — no visible change; routes,
  deep links, offline caching and the install prompt behave as before. For
  maintainers: `svelte.config.js` is gone (configuration lives in the
  `sveltekit()` plugin in `web/vite.config.ts`), imports use `#lib/...` with
  explicit extensions, and the service worker is built with
  `@katama-labs/vite-pwa-sveltekit`, a published copy of the pending upstream
  SvelteKit 3 support for `@vite-pwa/sveltekit` (#172 tracks switching back;
  a weekly workflow watches npm for the official release).
- **History search finds more** — it now also matches the coffee's name and
  roaster, the grinder, and the barista and drinker. Web, tablet and phone.
- **Reset preferences no longer unpairs this device** — it keeps the
  multi-device role, the hub address, the paired devices and the remembered
  DE1 and scale, so nothing has to pair again afterwards. On a remote it reads
  "Reset this device's preferences" and leaves the hub's settings on screen.
  Tablet and phone.

### Removed

- **Hand-off and take-over between devices** — the "Take over the DE1" and
  "Hand off" actions are gone; to move the machine to another device, turn off
  hub mode on the hub. Nightly users: update every device — devices on an
  older nightly can't connect to updated ones. Tablet and phone.

### Fixed

- **Hot water stops by weight above 250 ml no longer silently fails** — the
  amount is capped at 250 ml, the most the DE1 is asked for with a scale. Web,
  tablet and phone.
- **A scale that disconnects no longer leaves the next hot-water pour running
  to 250 ml unwatched**, and a scale that connects after the DE1 turns the
  weight stop on for the machine's button too. Web, tablet and phone.
- **A hot-water pour from the machine's button right after a reconnect still
  stops by weight.** Web, tablet and phone.

- **A second Start can no longer stop and restart a running shot, and Stop
  during the pre-shot flush no longer starts the shot** — a shot start is now
  one sequence: while it runs (profile upload, pre-flush, waiting for the
  machine) the Coffee button reads Stop, a second Start is ignored, and Stop,
  any other mode, or a disconnect cancels it. Before, a second Start during the
  pre-flush made a second sequence whose late Espresso request stopped the
  shot and restarted it on the spent puck, and stopping the pre-flush went on
  to the shot. After the pre-flush, the shot now starts only if the machine is
  back in Idle (a group-head button pressed mid-flush wins), and an Espresso
  request while the machine is already pulling a shot is ignored instead of
  passing through Idle. If the machine doesn't start the shot (one set to
  start only from the group head), Crema now says to start it on the machine.
  A mirroring tablet no longer sends its own post-steam purge to the primary,
  where it ran a second flush and could cancel the primary's shot start. Web,
  tablet and phone.
- **The heater voltage is written the way every Decent app writes it** — the
  mains voltage is now sent as 120 or 230; earlier builds sent 1120 or 1230,
  which no other DE1 app does. Web, tablet and phone.
- **An interrupted or stalled profile upload is no longer reported as loaded** —
  a Bluetooth error part-way through could leave the DE1 holding a mix of two
  profiles, which the next start or a group-head press brewed. A failed or
  stalled upload is now treated as failed, and Crema re-uploads your profile
  once the machine is idle (asking for about half a minute at most when
  nothing can answer). Switching profiles quickly, or starting a shot while
  Crema re-uploads, no longer fails the upload or drops the start, and a late
  report from a replaced upload can no longer fail the new one. Web, tablet and
  phone.
- **A step that ends on weight and also has its own pressure or flow exit no
  longer skips the step after it.** Web, tablet and phone.
- **Calibration changes are refused unless the machine is idle or asleep**, and
  implausible values (zero, not a number, out of range for the sensor) are
  rejected with a reason. Web, tablet and phone.
- **No more group-head-controller mode write before every shot** — the
  register is treated as unsafe by other DE1 apps. Steps can run up to 127 s,
  a profile's tank temperature is sent to the machine (and a profile without
  one no longer keeps the previous profile's tank target), and a steam timeout
  of 0 no longer stops steam immediately. Web, tablet and phone.
- **Profiles longer than the DE1's 20-step limit are flagged** with how many
  steps to remove instead of failing at Start, and recipes in pulled shots stay
  readable. A cup-warmer change made right after connecting is applied once the
  machine is identified, and an unrecognised heater-voltage reading says so
  instead of showing a wrong voltage. Web, tablet and phone.
- **On Android, a retried "stop" can no longer land after the next shot has
  started**, a write that times out no longer cancels the writes queued behind
  it, and a stop cancels only the write in progress.
- **Reloading during the firmware update's offline check no longer tells you
  to power-cycle early.** Web.
- **Android no longer drops the DE1 link during a quiet stretch of a firmware
  update.**
- **The built-in cleaning profiles are no longer saved to history as shots** —
  forward flush and Weber Spring Clean were typed as espresso, so they were
  recorded, debited from the bag and uploaded. Tea, pour-over, calibration and
  manual built-ins now carry their real type too. Web, tablet and phone.
- **On older DE1 firmware, Descale, Clean and Air purge wait for the cold-start
  profile to load** before they start; if it cannot load, or you load another
  profile while the machine is still heating, the cycle does not run and the
  app says which. Web, tablet and phone.
- **Original Decent Scales (firmware v1.0/v1.1) show weight again**, so
  stop-at-weight works with them, while Half Decent Scale frames with a bad
  checksum are still dropped. Also: Acaia scales that miss the first handshake
  start streaming without a reconnect; Eureka Precisa and Solo Barista commands
  use the write type those scales expect; a Decent Scale tare after a reconnect
  is no longer ignored; Hiroia Jimmy negative weights were 0.1 g off; Difluid
  timer stop also resets the on-scale timer; Timemore Dot stop-at-weight uses
  de1app's 0.5 s sensor lag.
- **Corrupt values no longer break the web app** — importing a shot file with a
  huge time value, or restoring corrupt flush or warm-up timeouts, could stop
  machine and scale processing until reload or break every DE1 connect (on
  Android, the connect-time settings were dropped); a corrupt duration no
  longer shows a 24-hour shot ending a day later. If the web app's engine ever
  crashes, it recovers and asks you to reload once the machine is idle,
  because shot settings such as stop-at-weight are off until you do (closing
  that notice no longer hides a later one); after repeated crashes it stops the
  engine, says so in an alert whose Reload works even mid-shot, and logs the
  stop once instead of an error per Bluetooth notification.
- **Nightly Android builds no longer crash on conditions that stable builds
  tolerate**, and `./gradlew assemble` / `build` package the optimized Rust
  library in release and nightly APKs.
- **A DE1 at the edge of range no longer fails its first connect outright** — a
  link that keeps coming up silent now backs off and shows the stuck-link hint,
  Crema still reads the machine's model, serial, firmware build and heater
  voltage after a shaky first connection, and Android no longer shows "Ready"
  before the DE1 has reported its state. Returning to the tab no longer
  reconnects a device you had just switched away from. Web, tablet and phone.
- **The update notice's "Reload" waits if a shot has started**, a newer update
  replaces an older offer, the offer comes back if Reload was tapped while the
  machine was busy, and the web app can be installed as a PWA again (the
  manifest link was missing). Pinned notices no longer cover the Coffee or
  Flush buttons, and their buttons are easier to tap. Web.
- **Clearing a shot's barista now clears it on Visualizer too** — even when
  Visualizer was unreachable at the time — and editing a shot in Crema (even its
  rating) no longer erases a barista stored on Visualizer; shots pulled from
  Visualizer show their barista. Web, tablet and phone.
- **Android barista and drinker names save when you stop typing**, not on every
  keystroke; search finds a shot's own grinder model; untitled shots read
  "Untitled shot" on every platform. The bean editor opens for bean ids with
  special characters, and three buttons got their icon spacing back.
- **A Visualizer outage or a dropped connection no longer signs you out** —
  only a refused sign-in does. Requests firing at once no longer race each other
  into a sign-out, a refresh cut short by a timeout no longer loses the rotated
  token, a request that never answers no longer stalls syncing, and pending
  Visualizer deletes are kept until you sign in again. Web.
- **If the web app's engine fails to download, Crema says so** with a Reload
  button instead of a bare error page. Deleting a bag from an editor opened from
  a roaster's shelf returns to that shelf.
- **"Sleep on quit" now puts the DE1 to sleep when you swipe Crema away** (and
  reopening right after no longer turns it off for the new session), and
  backing up — including the daily Google Drive backup at launch — no longer
  freezes the app on a large history. After a firmware update the
  background-connection notification no longer lingers with its wake lock, and
  tablet layouts follow the real window size in split screen and on foldables.
  Android.
- **The Brew start button is fully visible on 1024x768 tablets** (the DE1
  tablet's size) and other tablet sizes; short and phone-size screens scroll
  instead of hiding it, and the Quick Controls sheet works at phone width.
  Web.
- **Keyboard, screen-reader and light-theme fixes** — Quick Controls opens as a
  dialog that Escape closes, with its hidden controls out of the tab order;
  keyboard actions on bean and roaster cards do what they say instead of
  opening the drawer; the Profile and Bean pickers return focus when closed;
  screen readers hear which mode, preset and Settings option is selected; text
  meets WCAG AA contrast in light and dark themes, switches and text fields
  have visible edges, and the light theme paints from the first frame; bean
  editor fields, searches, filters, menus, ratings and charts are announced
  correctly; reduced-motion users no longer get animated scrolling. Web.
- **Factory reset erases everything** — on the web it removes shot telemetry,
  captures, bag photos and sign-ins, revokes Visualizer and Google Drive access,
  and stops other open Crema tabs from writing data back. Android "Erase all
  data" deletes every copy of your data, including backup copies, bag photos,
  recipes, sign-ins, the Visualizer and Decent activity logs and sync settings,
  and Bluetooth session captures; Android keeps at most 10 captures, none older
  than 14 days, and disconnecting Google Drive now revokes access at Google.
- **The privacy policy lists every service Crema contacts**, including the
  Decent shot upload, Google Fonts and the Google favicon lookup for roaster
  websites.
- **Restoring a backup asks before applying a webhook URL, wider Visualizer
  sharing, or turning on uploads, background sync or profile sharing** (web),
  showing a webhook's real host, and keeps the device's sharing settings
  (Android). Very large or malformed backup and import files are refused with a
  clear message, and bean and roaster links open only when they are web
  addresses.
- **Security hardening** — a narrower Content-Security-Policy for Google
  sign-in, a stricter webhook URL check, no leftover copies of Android sign-in
  files, no silent unencrypted storage of web sign-ins, and a Visualizer
  sign-in that cannot be stored encrypted now fails with a clear message
  instead of showing "Connected".
- **The web app now works offline and opens instantly** — the offline app
  shell (including the wasm core) had been built on every deploy but never
  switched on: nothing registered the service worker. It is registered now,
  so a return visit loads from the device even without Wi-Fi. A new release
  is never applied behind your back: an "updated — Reload" notice appears
  once the machine is idle (never mid-shot, mid-brew or during a firmware
  update), and the next launch picks it up regardless.
- **Restored and pulled shots lost their charts (web)** — a backup restore, a
  Visualizer pull and a Beanconqueror import stored each shot's summary row
  but never its telemetry series, so every such shot showed an empty chart
  and 0 samples after the next page load. The series is now written with the
  row.
- **History kept showing a shot the filter had hidden (web)** — with a search
  or a profile / bean / tag filter active, the detail pane stayed on the
  previously picked shot even once it no longer appeared in the list. It now
  shows the first matching shot, except that a shot you were sent to (a
  link, or a brew log you just saved) always opens, even when a remembered
  filter hides it.
- **A bag's "Shots" list showed "—" for every non-espresso brew** — the
  bean profile's recent-shots rows only ever read the espresso profile name,
  so a logged V60 or a custom-method brew (an "ORB recipe", say) had no
  title. The rows now use the same name History does: the profile, else the
  recipe, else the method. Web, tablet and phone. (#165)
- **A link that came up at the edge of range could read "Ready to brew" with
  no machine behind it** — GATT connected and subscribed, but the DE1 never
  answered the connect-time machine-state read, and an unknown state was
  shown as ready. "Ready" now needs a state the DE1 actually reported; until
  then the Brew hero says "Syncing with the DE1…". A link that cannot
  produce the state in two tries is treated as hollow and reconnected rather
  than kept. The last reported state is also cleared the moment a link drops,
  so a reconnect never replays "Idle" from before it. Web, tablet and phone.
- **A DE1 holding a dead link after a drop looked like "looking for the
  DE1" forever** — the DE1 takes one connection and advertises only while it
  has none, so a drop at the edge of range that never delivered a clean
  disconnect leaves it invisible until its own timeout or a power cycle.
  After two reconnect attempts that find nothing, the status now says so,
  with the remedies in order: toggle this device's Bluetooth, then
  power-cycle the DE1. On Android, when this device's own Bluetooth stack
  still holds the link, the app now reuses that link directly instead of
  scanning for an advertisement that cannot come.

### Notes

- **Multi-device: update every device together.** Remotes and hubs on
  different builds don't fully interoperate. A remote on an older nightly
  still saves the hub's settings over its own and still sends steam, hot water
  and flush changes, which a newer hub applies. A newer remote shows "—" for
  the settings an older hub doesn't send, and asks to adopt only the ones it
  does. An older hub still shows Hand off next to a newer remote, which
  ignores it (tapping it waits forever).
- **What changes for remotes:** they stop following the hub's units; steam,
  hot water and flush (including the steam heater on/off) are read-only on a
  remote; leaving a hub asks before taking its settings, and Keep mine writes
  this device's own machine settings when it connects; turning off Hub mode
  disconnects the hub from the machine until you tap Connect; Hand off is gone.

## [0.0.9] — 2026-10-15

Fixes a crash on Android 14 and later when turning on "Keep connected in the background" while the DE1 was connected.

### Fixed

- **Turning on "Keep connected in the background" could crash Crema
  (Android 14+)** — with the DE1 connected and idle, the one-time "nearby"
  setup paused the link a few milliseconds after the keep-alive service
  started, and Android kills an app whose foreground service stops before
  it shows its notification. The service now always goes foreground first
  and stops itself if it's no longer wanted. The "nearby" setup also no
  longer crashes on a device address Android won't accept. Tablet and phone.

## [0.0.8] — 2026-10-14

New: update your DE1's firmware from Crema (alpha), on every classic DE1. Crema now puts the DE1 to sleep after an idle time you choose (Settings → Machine → Sleep after, default 30 min). Android has one simpler reconnect setting per device, with Forget. Fixes for Decent shot uploads and for DE1 and scale reconnects in the browser.

### Added

- **Firmware updates (alpha)** — Settings → Machine → "Update firmware…"
  installs DE1 firmware from Crema. It is alpha: it has not yet been tried
  on a real DE1, and a click-through warning says so first. Pick Decent's
  Stable build (1333) or the Nightly / early-access build (1358); Crema
  downloads it from Decent's own update server and installs it only if it
  matches a copy it has verified byte for byte. Updating takes about 15–25
  minutes with the device charging and near the DE1, and ends with
  switching the DE1 off and on; Crema then reads the build back to confirm.
  Until then, and while the DE1 erases or checks the new firmware, Crema
  sends it nothing else (no settings, profile or sleep commands, also after
  a reconnect), and the update screen stays up until the DE1 restarts or
  you exit; it has its own Connect button for reconnecting the DE1 after
  the restart. You can cancel, after a confirmation, until the DE1 starts
  checking; the DE1 is then put to sleep and should keep its current
  firmware, since Crema only writes its spare memory bank. A failure offers
  Retry. The steps follow Decent's de1app and decaid: sleep the machine,
  erase, send 16-byte blocks one at a time, let the DE1 verify, power-cycle.
  Every classic DE1 model (DE1, DE1+, PRO, XL, CAFE, XXL, XXXL; no Bengle),
  as Decent's de1app does. On Android the
  update keeps running in the background, with the DE1 link at high priority
  so each block goes out faster; in the browser, keep the tab open
  and in front (and if the browser can't download Decent's file directly,
  download it from Decent and choose it). Web, tablet and phone.

### Fixed

- **No "ghost" scale after a cancelled or failed scale connect** — tapping
  Disconnect while a scale was still connecting, Re-pair with the chooser
  then cancelled, or a scale handshake that failed partway, could leave
  Crema thinking a scale was attached: shots then waited for a weight stop
  that never came, and hot water could run on to 250 ml because Crema
  expected the scale to stop it. Web.
- **Reconnecting the DE1 in the browser no longer drops the new link** —
  connecting while Crema was still retrying the old connection could let
  that old attempt land afterwards, drop the new connection and show
  "disconnected". Crema now stops retrying the old connection once you
  connect or disconnect, and ignores anything it reports afterwards. Web.
- **A DE1 that isn't on your Decent account no longer retries forever.**
  Decent answers HTTP 403 when the machine's serial isn't registered to the
  linked account (de1app `5b09f6aa`). Crema treated that as a passing server
  error: it re-sent the shot twice more, queued it to retry on every
  reconnect, and a backlog upload stopped after three of them with "HTTP 403".
  Now the first 403 says once "This DE1 (serial …) isn't registered to your
  Decent account — add it at decentespresso.com, then uploads resume." Later
  automatic uploads from that machine wait quietly, and Upload missing shots
  holds that machine's shots back while still uploading another machine's.
  The shots stay in the backlog. They upload after you add the machine and
  then sign in again, restart Crema, or tap Upload on a shot. Web and Android.
- **An older DE1 that reports serial number 0 no longer has its shots filed
  under "0".** Decent can never accept them under that serial (Decenza
  `6c83ca06`). The upload now waits, and says "Crema couldn't read this
  DE1's serial number yet". Web and Android.
- **Editing an uploaded shot no longer claims Decent has the edit when it
  doesn't.** Decenza found that decentespresso.com answers every replace
  (`?replace=1`) with "duplicate" and keeps its earlier copy (`f5c3ce3e`).
  Crema now reports "Decent kept its earlier copy of this shot — the edit
  wasn't saved there", once per session after an edit, and every time in the
  last-upload line and Recent activity. The earlier upload and its link
  stay. Web and Android.
- **A Wi-Fi sign-in page is no longer recorded as a Decent upload.** Only
  Decent's own JSON answer counts as stored. Any other reply that comes
  back as a success, such as a captive portal's page or a proxy's, now
  fails and is retried like a network error. Web and Android.
- **Decent uploads from Android are smaller and no longer time out at
  30 s.** The shot is sent gzipped (`Content-Encoding: gzip`), as Decent
  asked app authors to do (de1app `bd4b8c0c`, Decenza `7caec84f`): a typical
  shot shrinks from about 340 KB to about 40 KB. The wait for Decent's answer
  is now 60 s, as in Decenza; the server has taken 25-38 s to answer. Before,
  a slow answer timed out and the shot was sent a second time. The web app
  still sends the shot uncompressed: decentespresso.com doesn't yet allow
  browsers to send compressed uploads.
- **A Descale or Clean tapped right after connecting is no longer dropped**
  on DE1 firmware below build 1356. Crema reads whether a Group Head
  Controller is fitted a moment after connecting; a request made before
  that read landed went out as a plain write, which that firmware ignores
  while heating. An unread GHC now counts as fitted, as Decenza does
  (`d5f405fb`): the worst case on a headless machine is a throwaway
  warm-up profile. Web and Android.
- **The DE1 now goes to sleep after it's been left alone** — Crema relied on
  a firmware sleep timer that a stock DE1 doesn't have, so the machine could
  stay hot indefinitely (always on the web; on Android whenever the
  screensaver was off, its machine-sleep switch was off, or the machine was
  refilling or reconnecting at that moment). Crema now puts the machine to
  sleep itself after an idle period, as de1app, Decenza and decaid do.
  Touches, keys and navigation in Crema, commands, returning to the app and
  anything the machine is doing (espresso, steam, hot water, flush, descale,
  clean) count as activity; scale readings don't. It never sleeps mid-shot,
  while steaming, descaling or cleaning, during a profile upload or a guided
  brew. If the sleep can't be sent yet (reconnecting, or refilling on
  firmware below 1357) it keeps trying every 30 seconds; once the machine is
  asleep it isn't sent again, and nothing is sent while disconnected. Waking
  the machine at the group head starts the timer over. On a Bengle the same
  timeout is also set in the machine's own firmware timer. Web and Android.
- **The firmware card no longer says "Up to date" without checking** — on
  Android it said so whenever a DE1 was connected. Settings → Machine now
  shows the installed build and what it means against a dated list of
  Decent's builds: "Build 1358 · newest", "Build 1333 · stable", "Build
  1352 · newer than stable", "older than stable", or "newer than Crema
  knows", with a short note naming Decent's builds. The 2023 build 1363,
  which Decent withdrew, reads as "withdrawn" instead of newer than 1358.
  "Update firmware…" sits at the bottom right of the card; on a phone it
  shares the note's row, so the card is a row shorter. Web, tablet and
  phone (the phone hero gains the card).
- **No more advice to get build 1358 from de1app's stable channel** — the
  web card used to say to, though de1app's stable and beta versions install
  build 1333, and its "Update firmware…" button ended in "not yet
  implemented". The card now says which build is newer, and the button
  opens the real update.
- **Firmware verify request matches Decent's apps** — the request that asks
  the DE1 to verify an uploaded image now sets the map flag the way de1app,
  decaid and Decenza do.

### Changed

- **One reconnect control per device (Android)** — Settings → Machine →
  Connection now shows "Remembered DE1" with a **Forget** button and "Keep
  connected in the background"; the scale gets the same "Remembered scale"
  row under Peripherals and on the Scale page, and the Devices sheet's
  Auto-connect switches became Forget. A remembered device always reconnects
  after a dropout and on launch, as in de1app and Decenza. The separate
  "Reconnect when nearby" row and the pop-up after connecting are gone: its
  "Set up" searched for a DE1 that was connected, so it never found it.
  Android's "nearby" association is now part of "Keep connected in the
  background" — set up once (when the setting is turned on, or shortly after
  a connect while it's on), on an idle machine: Crema pauses the link so
  Android can find the DE1, Android asks to confirm, and Crema reconnects.
  Tablet and phone; Tablet charging's "Always on" also reads "Always" on web.
- **New setting: Settings → Machine → Machine sleep → "Sleep after"** —
  Never, 15, 30, 60, 90 or 120 minutes; default 30. One setting on phone,
  tablet and web, carried in backups. Upgrading Android users who had changed
  the screensaver delay and had it put the machine to sleep keep that delay
  (rounded to the nearest choice); everyone else starts at 30.
  "Sleep the DE1 when you quit Crema" moved into the same group.
- **The screensaver is screen-only** — "Sleep machine with screensaver" is
  gone; the timer above sleeps the machine whether or not the saver is on.
  Tapping the saver while the DE1 sleeps still wakes it by default (as in
  de1app), and the setting now says that starts heating. Android.
- **"Keep DE1 awake while Crema is open" is gone** — Crema no longer pokes
  the DE1 every minute while it's on screen (Android) or on every touch
  (web); it tells the machine you're present only when you actually use
  Crema, at most every 30 seconds. Web and Android.

## [0.0.7] — 2026-10-08

Brew Log for filter coffee: guided pour-overs with credited recipes, your own brew methods, and bean usage tracking.

• Faster Bluetooth reconnects when you come back to the app
• Upload shots to Decent's shot history
• Visualizer bean & roaster sync on Android, plus catalogue search when adding beans
• Filter archived beans; lists keep your place
• Crash-safe saving, and many scale, profile and machine fixes

### Changed

- **The rail's DE1 / scale buttons follow the connection state** — the dot is
  green only when connected and amber while connecting or reconnecting. A tap
  connects when disconnected, does nothing while connecting, and retries now
  while reconnecting (it used to end the reconnect attempts). When connected,
  a tap opens a small menu with the device name and **Disconnect**, so
  disconnecting takes two deliberate taps. Esc closes the menu. Web.
- **The Visualizer catalogue asks before it replaces what you typed** — the
  "Replace fields I've already filled" checkbox is gone. Picking a catalogue
  bag fills every empty field at once; when a field you filled has a
  different catalogue value, a dialog ("Some fields are already filled in")
  names those fields and offers **Keep mine** (fill only the empty fields) or
  **Use catalogue** (replace them too; a catalogue blank never erases).
  Dismissing it changes nothing. Differences in case or spacing don't count.
  The roaster form now has the same catalogue search (roasters by name, with
  country), filling name, website and country and linking the catalogue
  roaster. Picking a bag also files it under the right roaster: one already
  linked to that catalogue roaster, else one with the same name (ignoring
  case, spacing and punctuation), else a new roaster with the catalogue's
  name, website and country. That roaster's differing fields are listed in
  the same dialog. Web, phone and tablet.
- **Visualizer API spec updated to v1.17.2** (from v1.8.2) for the catalogue
  endpoints. A roaster's local "duplicate of" tag now stays on the device
  instead of being sent as Visualizer's catalogue link.
- **Visualizer edit sync no longer fails or loses edits on free accounts** —
  Premium-only fields are skipped; Premium status is checked on sign-in,
  daily, and on Test connection. Web and Android.
- **Decent uploads send the DE1 firmware as its build number** — the
  shot's `machine.firmwareVersion` is now just the CPU firmware build (e.g.
  `1352`), the same value Decent's own app sends. Shots recorded earlier
  with a longer label (`v1.43 build 1352`) are normalised when uploaded;
  a label with no build number in it is left out. Web and Android.
- **Editing an uploaded shot updates its Decent copy** — with Decent
  auto-upload on, changing the rating, notes, grind or bean of a shot that is
  already on your Decent account re-uploads it over the old copy
  (`replace=1`), once, a moment after you stop editing. Same trigger as
  Decent's own shot-upload plugin. Web and Android.

- **Every machine setting Crema owns is re-applied on connect, from one list
  both apps share** — besides the fan, refill point, two-tap steam stop,
  steam / hot water and flush settings, the connect now also sets the steam
  heater's phase flow rates, the hot-water heater's idle temperature and the
  espresso warm-up timeout (de1app's heater tweaks and defaults), and the
  active profile's tank-temperature target, so they survive a DE1 power
  cycle. New **Tablet charging** setting (Settings → Machine) for a tablet
  powered from the DE1's USB port: it defaults to **Always** (the port is
  never switched off, as before; decaid's default). Opt in to **Smart**
  (keeps the battery between 55 and 65 %) or **High** (90–95 %), Decenza's
  smart-charging modes, and Crema switches the port on and off, re-checking
  every minute and leaving charging on when you disconnect. Web, tablet and
  phone.
- **A Half Decent Scale on firmware 3 or newer stays connected while the DE1
  sleeps** — when the machine sleeps, Crema now puts such a scale into its
  SoftSleep mode instead of switching its display off or powering it down,
  and wakes it when the machine wakes, so there's no reconnect. The scale is
  identified by its answer to a capability probe plus its firmware version
  (decaid `f6c91efe`, `38f5c0a8`, `46e8c224`); older and original Decent
  Scales keep the previous behaviour. Web, tablet and phone.
- **Descale, clean and air purge work on a cold machine with older DE1
  firmware** — firmware below build 1356 silently ignores those requests
  while the machine is still heating. On such a machine (or one whose build
  hasn't been read) Crema now loads a one-step 1 °C profile, waits for the
  machine to report it has stopped heating, then sends the request, and puts
  your profile back afterwards (Decenza `b1ceab8c`, de1app, decaid). Firmware
  1356 and newer get the plain request as before. Settings → Water shows the
  running cycle with a Cancel button; a descale reads its real progress from
  the DE1's fixed 12-minute step schedule ("42% · Step 4 of 5 · 7 min 0 s
  left"). Web, tablet and phone.
- Calibration's 'Reset to factory' is hidden until the DE1 command is verified
- **Both flow readings now share the Flow card** (#92) — machine flow (ml/s)
  on the left, scale flow (g/s) on the right, so the two numbers being compared
  sit side by side. Dispensed water volume moved to the Weight card next to the
  scale weight. Web, tablet and phone.
- **Roaster cards open the roaster's shelf** (#86) — tapping a roaster in
  Beans → Roasters now shows that roaster's bags on the Bags tab, archived ones
  included (dimmed), with a pill to return to the full library. Roaster cards
  also say how many of their bags are archived. Editing stays on the pencil.

### Added

- **The web app reconnects your last DE1 and scale on launch**, where the
  browser lets a site list the devices it may use
  (`navigator.bluetooth.getDevices()`; in Chrome this is still behind
  `chrome://flags`). It waits for the device to advertise (up to 30 s) when
  the browser can watch for that, and connects without the chooser. A device
  you disconnected yourself is left alone until you connect it again; an
  unexpected drop keeps it eligible. Elsewhere nothing changes. Web.
- **Android: "Reconnect when nearby"** — after Crema first connects to a DE1
  or scale it offers, once, to let Android watch for that device (a one-time
  system confirmation filtered to that device). When it comes back into
  range Android tells Crema, which reconnects at once by address, even in the
  background, and may start the keep-alive service then (still only when
  "Keep connected in the background" is on and the device is charging).
  While the device is away Crema stops trying until Android reports it back
  (with one check every 30 minutes as a safety net). Turn it on, see its
  state or remove it in Settings → Machine (DE1) and the scale section.
  "Not now" is remembered. If the app has been closed completely, Crema
  reconnects when you next open it. Phone and tablet, Android 12 and later
  on devices with companion-device support.
- **Android: cheaper background reconnects** — once the quick retries after a
  drop are used up, Crema now hands the device to Android's own background
  connection (it connects the moment the device advertises, with no scanning
  by Crema) instead of scanning for it every minute. If that fails (the
  "GATT 133" some Bluetooth chips report), Crema goes back to scanning with
  the quick retries. Coming back to the app, Retry now and Bluetooth on still
  take the fast path straight away.
- **Reconnect timeline in diagnostics** — Settings → Advanced lists the last
  20 reconnects of the DE1 and the scale: what started each one (a dropped
  link, coming back to the app, Bluetooth turned on, launch, Retry now), how
  long it took to be ready, and how long each step took (waiting, scanning,
  connecting, finding services, subscribing, the post-connect reads or
  profile sync). Each one is also a line in the event log, and on Android in
  Copy diagnostics. Web, tablet and phone.

- **Android syncs beans and roasters with Visualizer** — Settings → Sharing →
  Sync gains Beans and Roasters direction rows, and **Sync now** runs the bean
  and roaster sync before the shots, as on the web: it pulls your Visualizer
  coffee bags and roasters into the library (Visualizer wins when both sides
  changed) and pushes new and edited ones back, with their catalogue links.
  Pushing needs Visualizer Premium; on a free account the sync only pulls and
  says so. Deleting a bag or roaster can also delete its Visualizer copy,
  and deleting a roaster can take its bags with it (as on the web).
- **Roaster duplicate merge on Android** — the Roasters tab suggests merging
  roasters with the same name ("Sey looks like SEY"). Merging moves the bags
  and tags the duplicate, which **Show dupes** brings back for an
  **Un-merge**. Web and Android now share one implementation of the
  duplicate detection, the merge and the bean-sync write bodies, in the core.
- **Adaptive v3 built-in profile** — de1app's update to Adaptive. It exits
  Pressurize at 7.7 bar (8.8 in v2) and limits extraction at 8.6 bar (9.5).
  Adaptive v2 stays available.
- **Stolen-machine check** — when the connected DE1's serial is on the list
  Decent publishes of machines stolen from customers or lost in transit,
  Settings → Machine shows a one-line notice. Nothing is blocked. The list is
  fetched at most once a day and cached; if it can't be fetched, nothing is
  shown. Web, tablet and phone.
- **Search the Visualizer catalogue from the bean form** — with a Visualizer
  account linked (free or Premium), the add/edit bean form has a "Visualizer
  catalogue" search. Type a roaster or bag name; pick a result to fill in the
  name, roaster, origin, process, variety, elevation, roast level, tasting
  notes and product link. Only empty fields are filled unless you tick
  "Replace fields I've already filled". The bag remembers which catalogue
  entry it came from. Web and Android.
- **Synced bags link to the Visualizer catalogue** — on Premium accounts, bean
  sync now sends the catalogue link with a coffee bag and its roaster, and
  pulls back links made on visualizer.coffee. A bag Crema never linked no
  longer clears a link set on the website. Web (Android has no bean sync yet).
- Recipes have a Notes field for filter, water recipe and other setup details (issue #10 feedback)
- **Your own brewing methods** (issue #10 feedback: "I only have an ORB this
  week — can I add it?") — "+ Add method…" in the log form, the recipe
  editor and the Scale page's Brew setup creates a method with a name, a
  style (pour-over, immersion, pressure or cold), an optional icon and
  optional dose / water / temperature that default from the style; it is
  selected straight away and joins every method picker. Brew setup offers
  "+ New recipe for ORB", shaped by the style, and your recipes for it are
  grouped under its name in Profiles → Brew recipes, where a new "Your
  methods" section renames, edits or deletes methods. Past brews keep the
  method's name after a rename or delete (each brew remembers the label),
  recipes that use a deleted method are kept and still run, and History's
  method filter lists your methods. After logging a one-off "Other…" brew,
  Crema offers once to save that name as a method. Custom methods ride in
  backups; older versions skip them. Web, tablet and phone.
- **Built-in brew recipes are now real, credited recipes** — the generic
  "V60 classic"-style starters are replaced by 13 published recipes, each
  shown with its author and a link to the source: James Hoffmann (1 Cup V60,
  Ultimate V60, AeroPress, French Press, Clever Dripper, Cold Brew, and an
  adapted Moka Pot), Tetsu Kasuya's 4:6 Method, the official AeroPress
  instructions, Tuomas Merikanto's 2021 World AeroPress Champion recipe,
  Stumptown's Chemex and Kalita Wave guides, and Hario's Syphon guide. They
  appear in Profiles → Brew recipes (grouped by method, marked Built-in) and
  in the Scale page's Brew recipe picker. Built-ins are read-only: "Duplicate
  to edit" makes your own copy, credited "Adapted from …"; they can be hidden
  but not deleted. Each method opens on its built-in default until you make
  another recipe the default. Espresso, drip and free-text methods have no
  built-in — the Brew setup says so and offers "+ New recipe". Untouched
  auto-saved "classic" starters are cleaned up on upgrade; ones you edited
  stay. Step labels now read as instructions and wrap in the live session,
  clocks show hours for the 12-hour cold-brew steep, and recipes you made
  are now included in backups (built-ins aren't — they ship with the app).
  Estimated brew times now include the drawdown: pourovers read their
  source's finish time (1 Cup V60 ~3:00, Ultimate V60 and 4:6 ~3:30, Chemex
  ~4:00), a recipe with an open-ended step shows a "+" (AeroPress ~2:45+), and
  a recipe with no timed steps (moka) shows no estimate instead of "~0:30".
  During a drawdown the live step shows "about 0:40 left", then how far past
  the expected time you are; it still finishes only when you tap.
- **Chemex and Kalita Wave brew methods** — new method chips (under "More"
  in the log form) with their own marks; Beanconqueror imports of Chemex and
  Kalita brews now land on them instead of V60 / pourover.
- **The Brew Log, Phase 1** (#10) — log what you brew off the machine: V60 /
  pourover, AeroPress, French press, moka, cold brew, drip, siphon, Clever, a
  manual espresso, or any method you type. "Log brew" in History (a button on
  web and tablet, the + button on phone) and "Log a brew" on a bag's detail
  open a short form: method chips, the active bag with its remaining grams,
  dose / water / grind / temp / time seeded from that bag's last brew of the
  method, and the rating / notes / next-time journal behind one disclosure.
  Saving takes the dose off the bag's Remaining — the bag-empty prompt fires
  at zero, like a live shot — and "Log again" on any brew re-fills the form.
  Brews sit in History beside your shots with a method mark, a quiet "logged"
  tag and 1:16-style water-in ratios; a Method filter appears once you've
  logged a second method, and the stats strip counts "Beans used". A logged
  brew's dose, water, temp and time stay editable, and a dose edit re-settles
  the bag. Beanconqueror imports now bring pourovers and other non-espresso
  brews in as Brew Log rows instead of skipping them, and backups keep them.
  Brews stay on your device: they are never uploaded to Visualizer or your
  Decent account and carry no machine stamp. On phones the form is a
  full-screen page with Save above the keyboard; on tablets a side sheet that
  keeps Save on screen in landscape; rotating mid-entry keeps what you typed.
  Web, Android tablet and phone.
- **Guided brews and brew recipes, Brew Log Phase 2** (#10) — the Scale page
  gains a Weigh | Brew switch. Brew picks a method and its recipe (dose, water,
  temp and a step list: bloom, pours, waits, steeps, drawdown), then runs it:
  one big clock, the current step with live weight against its target or a
  countdown, the next step previewed, and three controls (Finish, Pause,
  Skip). With a Bookoo connected the clock can start on your first pour and
  pour steps advance at their targets; without a scale, timed steps advance
  on their own and pour steps wait for a tap. Finishing opens the Log-brew
  form pre-filled with the real time, final water and recipe name, and a
  scale-fed brew saves its weight curve with stage bands to History. "Edit
  recipe" opens the editor right there (a dialog on web, a side sheet on
  tablets, a full page on phones) and Save brings you back to the same setup.
  Recipes live in Profiles as their own "Brew recipes" section (new,
  duplicate, make default, delete) — separate from machine profiles, and a
  recipe never talks to the DE1. Cues: the step card always flashes at a step
  change and just before a pour target; vibration is on and sound is off by
  default — the bell next to Start and Settings → Display switch them. On
  tablets and wide browsers the running session sits beside a live weight
  chart; in phone landscape it becomes a compact no-scroll layout; rotating
  mid-brew keeps the clock running. The brew chart draws the recipe's plan
  as a dashed "planned" staircase under the solid "poured" weight curve, live
  and in History (targets are saved with the brew, so editing or deleting the
  recipe later doesn't change it). Guided brews stay on your device like
  every Brew Log row. Web, Android tablet and phone.
- **Upload shots to your Decent account** (#84) — Settings → Sharing gains a
  "Decent account" card next to Visualizer. Sign in with your decentespresso.com
  email + password (exchanged once for a server token; the password is never
  stored) and every finished shot is uploaded to Decent's shot history + charts
  in the decaid `ShotRecord` format — the same endpoint and shape the tablet
  app's `shot_upload` plugin and decaid's `shot-upload.reaplugin` use, so Crema
  shots sit alongside theirs. Flushes under 5 s are skipped; "Upload unsent
  shots" backfills older shots. Once uploaded, "View on Decent" opens the
  shot's public share link (`decentespresso.com/shot/<serial>/<id>`, the same
  link Decent's own "copy link" button gives). The card shows the account's
  registered machines and warns when the connected DE1 isn't one of them (the
  server refuses those). Web, Android tablet and phone.
- **One Upload row in the shot menu** — History's per-shot menu folds every
  cloud destination into a single "Upload to Visualizer + Decent" entry that
  names whichever is still missing the shot (a re-upload once it is
  everywhere). Turn on one, the other, or both in Settings → Sharing; the
  menu never grows.
- **Share link** — once a shot is uploaded anywhere, the menu offers "Share
  link" next to "View on X" (one row per destination that holds it): copies
  the public link (visualizer.coffee/shots/… or decentespresso.com/shot/…).
  Android hands the link to the system share sheet. A Decent upload with no
  public link offers only "View on Decent" (your account history), never a
  link you can't share.
- **Catch up when you enable, not later** — signing in to a destination, or
  turning its "Upload finished shots" on, asks once whether to upload the
  shots already on this device. Afterwards History carries one "Upload N"
  button for everything missing from any enabled destination (tooltip gives
  the per-destination split). Replaces Visualizer-only "Upload all" and the
  Decent "Upload unsent" settings row.
- **History tells the truth across destinations** — the row pip is filled
  when the shot is on every enabled destination, hollow when it is missing
  from one, with the breakdown in its tooltip. One completion notice per shot
  ("Uploaded to Visualizer + Decent", or naming the one that failed) instead
  of one per destination, and one "Recent activity" log tagged by
  destination.
- **Uploads that behave** — a shot is never uploaded twice to the same
  destination at once, "Upload N" and the Settings catch-up share one run,
  the run stops when you go offline or after three failures in a row, and a
  shot Decent refuses is not offered again until you upload it by hand. Web
  retries Decent uploads that failed offline once you are back online.
- **Backups keep upload status** — a backup now carries each shot's Decent id
  and the machine it was pulled on, so a restore doesn't offer to upload
  everything again.
- **One Decent shot format** — the `ShotRecord` converter and Decent's reply
  handling now live in the shared core, so web and Android upload identical
  shots (previously the two drifted on mix-temperature targets, steam
  temperature, TDS/EY and roast dates). A server reply of `0` is treated as an
  expired login instead of a successful upload.

### Fixed

- **Coming back to Crema reconnects at once** — returning to the app (or
  unlocking the phone onto it, or the browser tab coming back into view)
  now retries a dropped DE1 or scale immediately and restarts the fast
  retries, instead of waiting out the up-to-60-second quiet retry. A device
  you disconnected yourself stays disconnected. While a device is
  reconnecting, the Devices panel and Settings say so and offer **Retry
  now**. On Android the DE1 now really does look for the machine's
  advertisement before reconnecting (a short scan filtered to its address,
  which also works with the screen off), and the scan-free reconnect by
  address works again when Bluetooth comes back on: both were being
  silently skipped. Web, tablet and phone.

- **A crash or power loss mid-save can no longer wipe your data** — on
  Android, shot history, beans, profiles, recipes and settings are written to
  a temporary file and swapped in atomically, with the previous version kept
  as a backup (each browser value is already replaced atomically).
  A file (or browser-stored value) that can't be read is no longer replaced
  with an empty one: it is kept aside (`<name>.corrupt-<time>` on Android,
  `<key>.corrupt` on the web), the Android backup is used when there is one, and a
  one-time notice says what couldn't be read, with Share (Android) or
  Save copy (web) for the damaged data. A browser storage quota error is
  reported instead of silently not saving. Web and Android.

- **Archived beans can be filtered** ([#124](https://github.com/geota/crema/issues/124))
  — Archived is now one more status that combines with the roast, tag and
  roaster filters, the search and the sort, instead of a separate view where
  only sorting worked. A new **Include archived** chip shows archived bags,
  dimmed, alongside the rest under All or Favourite; it is off by default, so
  the list looks the same until you turn it on. Every chip count now reflects
  the other filters you picked, and the roast bands are the same on web and
  Android (a level-4 bag is Medium on both). Profiles get the same fix: the
  **Hidden** built-ins can be filtered by roast (and on web by beverage and
  tag) and searched. Android now shows tag chips on Beans too. Web, Android
  phone and tablet, with the filtering in the shared core.
- **Coming back to a list keeps your place** (#123) — closing a bean,
  shot or profile, backing out of an editor, switching tabs or filters, or
  rotating between the phone and tablet layouts no longer jumps the list
  back to the top or resets its filters, search and sort. Beans (every tab
  and filter combination, Include archived included), Roasters, History, Profiles and brew
  recipes, and Settings each return to the same item, even if it moved;
  if you archived or deleted it from its detail, you land next to where it
  was. Web and Android (phone and tablet).
- **Bean and roaster sync now follows the direction you picked** — a
  Beans or Roasters direction of **Pull** no longer writes to Visualizer on a
  Premium account, and **Backup** no longer pulls; Off, Backup, Pull and
  Two-way now each do exactly what they say. Web and Android.
- **Syncing beans no longer pushes every bag back to Visualizer** — a bag or
  roaster pulled from Visualizer kept a fresh "edited" time, so the next
  sync on a Premium account sent all of them back. A pull now keeps the
  bag's own edit time, so only bags and roasters you actually changed are
  sent, and a change you made here since the last sync is no longer
  overwritten by the Visualizer copy. Edited roasters are now sent too.
  Pulling from Visualizer also no longer clears a bag's local details —
  grams left, bag size, notes, origin, roast date, a roaster's website —
  because Visualizer's bag and roaster lists only carry names and links, and
  new bags and roasters now pick up their full details. Web and Android.
- **Visualizer shows the first profile step** — the step markers Crema sends
  with each shot (`state_change`) counted frames from 0, and Visualizer reads 0
  as "no marker", so the step out of the first frame never showed. Markers now
  count from 1, and importing a Crema v2 shot file reads the frames back.
  Re-uploading a shot first uploaded by an older version makes a new copy on
  Visualizer rather than updating the old one (Visualizer matches re-uploads by
  their exact data).

- **Visualizer notes no longer show HTML tags** — Visualizer switched shot
  notes (bean, espresso, private) and coffee-bag notes to rich text in July.
  Pulled notes came into Crema with `<p>` and `<br>` in them, and notes Crema
  sent were stored as one run-on line. Crema now converts at the wire: rich
  text becomes plain text (paragraphs, line breaks, lists and `&amp;`-style
  characters kept) on pull, and plain text becomes paragraphs on push. Older
  plain-text notes still read as they are.
- **Visualizer's 30-shots-a-day free plan stops a backlog upload cleanly** —
  when a free account reaches its daily cap, "Upload all", the Settings
  catch-up and Sync now stop after the first refusal instead of trying every
  remaining shot, and say "Visualizer's free plan uploads up to 30 shots a day
  — the rest will upload tomorrow". The rest stay unsynced for the next pass.
  Web and Android.
- **Visualizer rate limiting is retried** — a "too many requests" reply (429)
  now waits a minute (then longer) and retries, instead of failing the shot.
  Web and Android.

- **Beanconqueror brew times** — Beanconqueror stores a brew time as whole
  seconds plus the sub-second remainder. Crema read the remainder as the whole
  time on import (a 28.45 s brew came in as 0.45 s) and wrote the total into
  the remainder on export (Beanconqueror showed about double). Both directions
  now use seconds + remainder; a value of 1000 ms or more is still read as a
  total. Brews imported before this fix keep their old (wrong) times — they
  can't be told apart reliably, so re-import from Beanconqueror to correct them.

- **Water tank readouts no longer read ~5 mm (~135 ml) high** — the sensor offset was being added twice; tank ml, %, depth and the "refill soon" cue now match de1app and Decenza. Web, tablet and phone.
- **No more false "water low" warnings while the pump runs** — the tank
  sloshes by about a third of its depth under the pump; the level is now
  smoothed over ~3 s in core (Decenza parity), so the readout and the low-water
  warning follow the real level. Web, tablet and phone.
- **No surprise sleep right after a refill** (Android) — on DE1 firmware older
  than 1357, a sleep requested while the machine is asking for water is held by
  the firmware and fires the moment the tank is refilled. The screensaver and
  sleep-on-quit no longer send it in that state.
- **No "front power switch is off" flash while the machine heats** — the DE1
  briefly reports that fault on every wake and warm-up. Crema now shows it only
  on firmware 1337+ and only once it has lasted 6 s (Decenza parity), so the
  `machineError` webhook no longer fires on a heating machine.
- **The shot-start auto-tare waits for a still scale** — taring a load cell
  that is still ringing (cup just put down, GHC just pressed) baked the wobble
  in as the zero, and stop-at-weight then stopped grams late. The tare now
  fires once the last four readings sit within 1 g (Decenza parity), with the
  old tare-at-first-flow as the fallback; a cup put down during preheat gets
  its own settled re-tare. The scale's residual zero at first flow (up to 2 g,
  only after a tare was seen to land) is corrected for the whole shot, so the
  stop and the saved yield are no longer short by the drift.
- **The firmware check knows DE1 firmware v1358** — the latest release (cold
  maintenance, sleep and air-purge while out of water), so a v1352 machine is
  now offered the update.
- **The cup-warmer card is Bengle-only** — Bengle is machine model 128 and up
  (de1app and decaid agree). Crema was gating it on models 4–7, which are the
  DE1XL / CAFE / XXL / XXXL, so those machines were shown a cup-warmer control
  for hardware they don't have and a real Bengle didn't get it. Bengle also
  now shows its name in the machine model row.
- **The steam heater turns off during Clean, Descale and Air purge** (de1app
  parity) and back to your setting when the cycle ends; your saved steam
  temperature is never changed.
- **Calibration readouts only show the machine's stored values** — the DE1
  echoes every calibration read and write back on the same channel, and Crema
  used to read those echoes as values. Only real value replies (WriteKey 0) are
  shown now, and the number shown is the stored value field every reference app
  reads. Needs a check on a real machine.
- **No false "First step skipped" on fast-filling profiles** — the shot
  summary now confirms a frame's pressure / flow exit when one more sample's
  worth of the observed rise reaches the threshold (Decenza parity), instead of
  a fixed 0.1 margin; a flat or receding reading gets no allowance.
- **A DE1 that disconnects mid-shot stops the scale's timer** — the scale stays
  connected and used to keep counting.
- **Android backups keep brew details** — a backup made on Android dropped
  each brew's method, recipe name, water, temperature, next-time plan and
  guided weight curve; they now survive backup and restore.

- Guided brews let you choose the bean before you start (issue #10 feedback)
- **Built-in profiles' preinfusion handling and stop-at-volume now match
  de1app.** Basic pressure and flow profiles now tell the DE1 how many of
  their leading steps are preinfusion, counting the pressure profiles'
  "forced rise" steps, exactly as de1app works it out. 24 built-ins
  (Default, Best overall pressure profile, Classic Italian, the lever and flow
  profiles…) used to send 0. Stop-at-volume now counts only the water poured
  after preinfusion, so it no longer stops a shot early. Basic profiles take
  their volume and weight targets from the keys de1app uses, which corrects
  stale 135 / 180 / 74 ml volume targets. Built-ins now carry their own
  stop-at-weight target instead of a flat 36 g (for example Blooming Allongé
  135 g, Filter 2.x 100 g). Every built-in's preinfusion count, volume and
  weight target was checked against de1app's own calculation.
- **Per-step weight exits work.** A step's weight target (A-Flow's Infuse:
  2–4 g) used to be dropped when profiles were loaded, so A-Flow held its
  Infuse step for up to 60 s. It is now kept, and with a scale connected
  Crema moves the DE1 to the next step when the cup reaches that weight. It
  allows one skip per step and re-sends the skip if the DE1 doesn't move on.
  It never skips the last step while a stop-at-weight target is set. The
  weights follow the profile you select, so they also work after a page
  reload or app restart when the DE1 already holds the profile and Crema
  skips the re-upload.
- **Imported `.tcl` profiles keep multi-word titles** — Visualizer's `.tcl`
  downloads leave titles like `D-Flow / Q` unbraced, which failed to import or
  scrambled the profile. Title, author and notes now read to the end of the
  line. The dose is also read from de1app's `profile_grinder_dose_weight`.

- **Decent Scale on v1.2 firmware shows weight again** — the original Decent
  Scale on firmware v1.2 sends a longer weight message that Crema dropped, so
  the scale showed no weight. Repeated tares are no longer ignored, and the
  scale's firmware version is read correctly.

- **Acaia scales no longer stop shots early** — timer and button messages
  from Acaia scales were sometimes read as weight, which could make
  stop-at-weight end a shot far too soon. Messages that arrive together are no
  longer dropped either.

- **Atomheart Eclair connects** — Crema now uses the Eclair's current
  Bluetooth identifiers, so the scale can be found and connected, and shows
  its battery level.

- **Skale II, Acaia (first generation) and Timemore Dot stay connected on
  Android** — commands are now sent the way these scales expect, so a missed
  reply no longer freezes the connection mid-pour.

- **Skale II reads the right weight** — weights reported at a different
  precision were off by a factor of 10 or more.

- **Bookoo ignores damaged weight messages** — a corrupted message can no
  longer show, or stop a shot on, a bogus weight.

- **Timemore Dot reads every weight** — weight is read from every message the
  scale sends at once, and a battery message is no longer mistaken for weight.

- **DiFluid Microbalance Ti connects** — Crema now recognises the Ti. The
  DiFluid Microbalance also no longer drops weight readings that arrive
  together.

- **Stop-at-weight learning now remembers a real shot's drip and flow;
  corrupted learning data is kept aside instead of silently reset** — each
  batch of three shots used to store the median drip and the median flow
  separately, usually from two different shots, so the remembered pair
  described no shot that happened. It now stores the shot whose stop lag is
  the batch's median. This is a correctness fix, not an accuracy upgrade:
  Decenza, which made the same change, measured about 1% difference. A
  learning file that no longer reads is now copied aside (web:
  `crema.saw-model.v1.corrupt` in local storage; Android:
  `sawModel.corrupt.json`) with a warning in the log, and learning starts
  fresh, instead of being overwritten by the next shot.

### Security

- **Credentials wrapped at rest (web)** — the Visualizer OAuth tokens and the
  Decent account token are now stored AES-GCM-encrypted under a
  non-extractable Web Crypto key kept in IndexedDB, so a copy of browser
  storage no longer contains a usable session. Existing plaintext tokens are
  wrapped on first read. This is a second layer behind the CSP; script running
  on the origin can still use the tokens, as before.
- **Credential files excluded from device transfer (Android)** — data
  extraction rules keep `visualizer.json`, `decent.json` and `drive.json` out
  of cloud backup and device-to-device transfer (`allowBackup="false"` alone
  does not stop the latter on every manufacturer). Shots, beans, profiles and
  prefs still transfer.
- **Credentials wrapped at rest (Android)** — the Visualizer, Decent and Drive
  tokens are sealed with a non-exportable Android Keystore AES-GCM key;
  existing plaintext files are sealed on first read. If the key is lost the
  app asks you to sign in again rather than failing.
- **No lost encryption key across tabs (web)** — two tabs opening at once can
  no longer each create their own key and strand the other's tokens; a token
  that can't be read asks you to sign in again.

## [0.0.6] — 2026-08-07

More reliable Bluetooth reconnects — the app recovers on its own after long idle periods, no more force-quit needed.

• Bean search finds any recorded term and tolerates typos
• See a bean's photo and details without opening its editor
• Water & maintenance items are easier to scan at a glance
• Shot log now flags when a pour ends before your stop target was reached

## [0.0.5] — 2026-07-31

### Fixed

#### Stop-at-weight reliability
- **Stop targets survive a DE1 reconnect** — the long-running "stop at weight is
  intermittent" report. A reconnect rebuilt the core and dropped every configured
  stop target; shots started at the group head never re-pushed them, so the shot
  ran with no stop of any kind and recorded an empty stop reason. Restarting the
  app "fixed" it, which is why it looked like a scale fault.
- **The Brew stop-conditions card reads the core's armed projection** instead of
  re-deriving from UI state, so it can no longer show a confident target the core
  never armed. A guard that cannot fire (no scale) is flagged inline, and "nothing
  will stop this shot" is stated rather than rendered as an empty card.
- **A manual tare mid-pour is refused** — taring during extraction corrupts
  stop-at-weight.
- **Last-shot diagnostics are frozen to disk** at shot completion and surfaced in
  Copy diagnostics, so a shot problem reported hours later still has its event
  trail. Tank level is logged only when it changes, which had been flooding the
  buffer at ~2.4 lines/s.

#### Water level
- Corrected for the sensor offset, shown in the user's units, and read against the
  machine's own refill point, with a configurable low-water warning in percent or
  millilitres.

#### Visualizer
- Dispensed water is uploaded at the ecosystem's 0.1x wire scale (it had been
  10x high), and the profile frame index is emitted as `state_change` so uploaded
  shots get their step bars.
- Per-shot upload and re-upload with confirmation toasts.

#### Machine
- The DE1 sleeps when Crema is quit, and its own user-presence sleep is armed.
- Google Drive sign-in reports a refused authorisation instead of hanging.
- Nightly builds no longer tell users on the latest nightly to update.

### Added

#### Service modes are visible
- Mode glyphs stay dimmed until the heater each mode draws on is up to
  temperature — one rule in the core, shared by all three shells, replacing a
  hardcoded 130 °C threshold that never lit for a 120 °C steam target.
- The temperature card retargets to steam or hot water while that mode runs,
  demoting rather than dropping the group reading.
- The Phase card carries the running mode's progress against the firmware
  timeout — it has no profile frames to show during a service mode anyway.

### Changed
- Tablet layout fixes for ~8" and wide 240 dpi displays, and the Visualizer
  upload action stays reachable when signed out.

[0.0.5]: https://github.com/geota/crema/releases/tag/v0.0.5

## [0.0.1] — 2026-06-29

Initial release. Crema is an open-source (GPL-3.0) companion app for the
[Decent Espresso DE1](https://decentespresso.com/) — a clean-room reimplementation
of the DE1 tablet experience as a fast, type-safe web PWA, with a parallel native
Android app. Both shells share one sans-IO Rust core for the Bluetooth protocol,
shot state machine, and domain model.

### Added

#### Brewing & machine control
- **Live brew dashboard** — real-time pressure / flow / temperature / weight
  telemetry, a multi-channel chart whose time axis auto-grows with the shot, a
  phase indicator, and shot-completion metrics (time, yield, ratio, peak pressure).
- **Quick Controls** — steam, hot water, and flush with configurable targets, plus
  auto-tare and stop-on-weight.
- **Profile library** — the 88 standard de1app profiles built in, plus create / edit
  custom multi-frame profiles and live-preview each profile's intended
  pressure/flow curve.
- **Group-head controller (GHC)** — surfaced read-only; Crema correctly defers to the
  firmware's group-head start gate rather than fighting it.

#### Data
- **Shot history** — every pour recorded locally with full telemetry curves, linked
  to beans and roasters, with multi-shot overlay comparison and round-trip
  community-v2 `.shot.json` import/export.
- **Bean & roaster library** — track bags, roast dates, and grinder settings, attach
  optional bean-bag photos, and retroactively rebind a shot to a bean with snapshot
  semantics.
- **Maintenance tracking** — water-filter, descale, and cleaning reminders with
  one-tap buttons that drive the DE1's built-in cycles.

#### Hardware
- **DE1 over Bluetooth** — connect, control, and stream telemetry via the DE1's
  public BLE GATT protocol, with the wire format verified against the de1app and
  reaprime reference implementations.
- **Bluetooth scales** — Bookoo Themis, Decent Scale, Acaia (Lunar / Pyxis / Pearl),
  Skale, Eureka Precisa, Hiroia Jimmy, Difluid, Felicita, Atomheart Eclair, Varia
  Aku, and Smartchef.

#### Sync & backup (all opt-in, local-first by default)
- **Visualizer** — OAuth 2.0 + PKCE sign-in and two-way sync of shots, beans, and
  roasters with last-write-wins conflict resolution.
- **Google Drive backup & restore** — whole-app backup (preferences, profiles, shot
  history, and the bean/roaster library including photos) to your own Drive,
  strictly user-initiated.

#### Platforms
- **Web PWA** — runs entirely in the browser, offline-capable, nothing to install;
  Bluetooth pairing needs a Chromium-based browser. Hosted at
  [crema.maceiras.dev](https://crema.maceiras.dev).
- **Android** — native Jetpack Compose app with dedicated tablet and phone layouts
  and background BLE, distributed via Google Play, IzzyOnDroid, and a nightly
  Obtainium train.
- **Shared Rust core** — protocol codecs, shot state machine, profile model, and sync
  logic compiled to WebAssembly (web) and exposed via UniFFI (Android), so both
  shells stay in lockstep.

### Notes
- Crema is **unofficial** and not affiliated with Decent Espresso.
- This is an early release, built with heavy LLM-assisted development, and provided
  **as is** with no warranty — see the [Terms](https://crema.maceiras.dev/terms).
  Take particular care with machine-control settings (mains voltage, calibration,
  firmware updates).

[0.0.1]: https://github.com/geota/crema/releases/tag/v0.0.1
[0.0.6]: https://github.com/geota/crema/releases/tag/v0.0.6
[0.0.7]: https://github.com/geota/crema/releases/tag/v0.0.7
[0.0.8]: https://github.com/geota/crema/releases/tag/v0.0.8
[0.0.9]: https://github.com/geota/crema/releases/tag/v0.0.9
[0.10.0]: https://github.com/geota/crema/releases/tag/v0.10.0
[0.11.0]: https://github.com/geota/crema/releases/tag/v0.11.0
[0.12.0]: https://github.com/geota/crema/releases/tag/v0.12.0
[0.12.1]: https://github.com/geota/crema/releases/tag/v0.12.1
[0.13.0]: https://github.com/geota/crema/releases/tag/v0.13.0
