# Changelog

All notable changes to Crema are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and Crema aims to follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.15.1] — 2027-01-01

A small update for the web app. The recipe library is now one list, with the brewing method on each card and your own recipes first. The "Opening Crema…" message no longer flashes by on every start. Nothing changes on Android.

### Changed

- **Web: the recipe library is one list.** Each card names its brewing method, instead of a heading over every method. Your own recipes come first.

### Fixed

- **Web: "Opening Crema…" no longer flashes by on every start.** It shows only when starting takes longer than usual.

## [0.15.0] — 2027-01-01

• Hot water can follow the shot by itself, for an Americano: DE1s started at the group head, firmware 1359+. Off by default.

New since 0.13:
• Recipes, step by step, with popular drinks built in.
• Dose scale, saved cups and jugs.
• Steam time from your milk's weight.
• Widget, screensaver, notifications.
• Home Assistant over MQTT.
• An earlier shot behind the live graph.
• Bookoo scale options.
• Many fixes.

### Added

- **Hot water after the shot** — now in the stable app and on the web, for a DE1
  that starts from its group head and has firmware 1359 or newer. Turn it on
  in Settings, under Brew defaults: when a recipe goes from the shot straight
  to hot water, Crema starts the water about 4 seconds after the shot. Off by
  default. It needs a cup scale, auto-tare on, and a cup under both spouts. It
  follows only a shot that Crema stopped at its weight or volume; after any
  other, the water waits for you. A DE1 that Crema
  can start itself still has it only in Android nightlies, for trying (#864).

## [0.14.0] — 2027-01-01

• Recipes: espresso, milk drinks and hand brews, step by step on Brew, with popular coffee drinks built in.
• Dose scale: a second scale for your beans, and saved cups and jugs.
• Steam time set from your milk's weight.
• Home-screen widget, screensaver and notifications.
• Home Assistant over MQTT.
• An earlier shot drawn behind the live graph.
• New options for Bookoo scales.
• Fixes: steadier reconnecting, and many more.

### Added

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
- **Other milk or another time for one cup** — while a recipe's Steam step is
  still to come, the Steam card in Quick Controls sets this cup: 150 g of milk
  instead of the recipe's 130 g, or 25 s. ↺ goes back to the recipe's, and the
  next cup has the recipe's again. A paired phone sets it on the tablet too.
  Your own steam time stays as it is (#1207). Android.
- **Other milk or another time for one cup** — while a recipe's Steam step is
  still to come, the Steam card in Quick Controls sets this cup: 150 g of milk
  instead of the recipe's 130 g, or 25 s. The value is in italics, ↺ goes back
  to the recipe's, and the next cup has the recipe's again. Your own steam
  time stays as it is (#1207). Web.
- **Set this cup's dose for a hand brew recipe** — a recipe on Brew has a dose
  stepper. The pours follow the dose you type, so the ratio stays: 20 g on a
  15 g, 250 g recipe pours 333 g, and "Keep 250 g" keeps the recipe's water.
  It lasts for this cup, until the first pour starts. Save puts it on the
  recipe, or on your own copy of a built-in one. A remote sets it for a recipe
  that also uses the DE1. Android.
- **Set this cup's dose for a hand brew recipe** — a recipe on Brew has a dose
  stepper. The pours follow the dose you type, so the ratio stays: 20 g on a
  15 g, 250 g recipe pours 333 g, and "Keep 250 g" keeps the recipe's water.
  It lasts for this cup, until the first pour starts. Save puts it on the
  recipe, or on your own copy of a built-in one. Web.
- **The recipe behind a cup** — in History, a shot or brew made from a recipe
  opens with what each step asked and what it did, how the run ended, and a way
  to its other shots. Make again picks the recipe in Brew; nothing starts until
  you press Start. If the recipe was deleted, Save as recipe brings it back from
  the copy the cup kept (#1218). Android.
- Five icons that showed as a question mark are drawn: Save as recipe and Tags in
  History, no bean in the bean picker, and zoom and Restore on a bag. Android.
- **The recipe behind a cup** — in History, a shot or brew made from a recipe
  opens with what each step asked and what it did, how the run ended, and a way
  to its other shots. Make again picks the recipe in Brew; nothing starts until
  you press Start. If the recipe was deleted, Save as recipe brings it back from
  the copy the cup kept (#1218). Web.
- The times on "Save as recipe" and "Update … from this" match History's rows
  (14:36). Web.
- **Recipes in the History list** — a shot or brew made from a recipe shows the
  recipe's name, who it was for, and what the other steps did ("+ milk 152 g ·
  33 s"). A cup with no shot, like a tea or a hot chocolate, shows its steps and
  how long it took (#1224). Android.
- **Recipes in the History list** — a shot or brew made from a recipe shows the
  recipe's name, who it was for, and what the other steps did ("+ milk 152 g ·
  33 s"). A cup with no shot, like a tea or a hot chocolate, shows its steps and
  how long it took (#1224). Web.
- **Not part of a recipe** — in History, the recipe menu of a shot takes it out
  of its recipe. The shot stays with its notes and rating, the rest of the run
  stays in the list, and Undo puts the shot back (#1225). Android.
- **Not part of a recipe** — in History, the recipe menu of a shot takes it out
  of its recipe. The shot stays with its notes and rating, the rest of the run
  stays in the list, and Undo puts the shot back (#1225). Web.
- **A recipe shows its own icon.** The Library, the Brew picker and History draw the icon a recipe was given; without one, its method's brewer; otherwise a cup (#1229). Web and Android.
- **Milk recipes from Decenza and DSx2 can be made** — their steam now imports
  as a Steam step instead of “Needs a newer Crema”, so a latte from either app,
  or one Crema shared as a Decenza file, runs here. What a Crema recipe has no
  setting for (the steam flow, DSx2's jug, Decenza's “Heater off”) is named in
  the preview as left out. Importing starts nothing.
- **Home automation settings in backups** — A backup now carries the MQTT
  broker's address, the sign-in's username and what is published, for the app
  that made it (Android or web). Never the password, or the certificate you
  trusted. A restore leaves MQTT off and never turns "Allow commands from your
  hub" on. Both apps.
- **Pick a profile from Home Assistant** — with "Allow commands from your hub"
  on, your pinned profiles are listed there. The one you pick is what Brew
  shows, and a recipe that was ready but not started is left. Nothing starts,
  and a pick is refused while something is being made. Other hubs send the
  profile's name to `profile/set` (#1322).
- If a recipe's record can't be saved at all, Crema now says so once, and
  whether what the recipe made is in History. Paired phones show the same note.
  Android, web.
- **Headlines on the screensaver** — Wikipedia's "In the news" and up to 5 RSS, Atom or JSON feeds you add, 1 to 3 at a time, each with its source. Off by default, in Settings › Display › Screensaver. Your browser reads each feed directly, over https only, and keeps its titles only. Many sites don't let a browser read their feed; those may work in the Android app (#1368). Web.
- **Screensaver headlines in backups** — your feeds and their switches are in backups, and a backup from Android restores them on the web and the other way round (#1368). Android and Web.
- **Weather on the screensaver:** a row with the temperature, the conditions and today's high and low, for a place you type. Off until you set one, in Settings › Display › Screensaver. From Open-Meteo.com, which gets only the name you search for and then the place's position, rounded to about 1 km (#1368). Web.
- **Pick a recipe's icon.** In the recipe editor, tap the icon or its row in Details and choose a cup, a brewer or a glyph; Automatic goes back to the method's brewer, or a cup (#1378). Web and Android.
- **Recent headlines** — Settings › Screensaver › Headlines shows the last 20
  read, with their source and age. Tap one to open its page in your browser. A
  feed's row says how old its newest item is (#1379). Android.
- **Recent headlines** — Settings › Display › Screensaver shows the last 20 headlines read, with their source, age and site. Tap one to open its page in a new tab. A feed's row says how old its newest item is (#1379). Web.
- **Group still warming** — after a warm-up the DE1 says Ready while its group
  is still about 10 °C under the target. A quiet line under Ready now shows how
  far it has come, such as "Group still warming · 78° → 88°", until it's warm
  or you start something (#1486). Android and web.
- **Set a recipe's milk before you start it** — on a recipe that pulls one shot,
  the Steam row on Brew opens the milk for this cup before the first Start, not
  only once it has started. Web (#1494).
- **Change a recipe's dose and yield on Brew for one cup** — a recipe that
  pulls one shot has a dose stepper on its card, with the yield it makes beside
  it and Keep or Scale under it. Tap the Shot row for the yield, or the Steam
  row for its milk, before Start too. Changed numbers are copper and italic,
  and lock when the shot starts. When the drink is Done, the card says what the
  next cup goes back to, with Save. A paired remote can change the hub's shot
  too. Opening one of these editors stops hot water that would start by itself;
  it then waits for your tap (#1494). Android.
- **A recipe's dose and yield change for one cup** — with a recipe on Brew that
  pulls one shot, this cup's dose and yield are the recipe's before you tap
  Start. A dose you type scales the yield, and hot water that goes by the shot
  follows. Reset all covers the milk too, and another pick offers Undo for all
  of it. Save after the cup is Done writes what that cup was made with, whatever
  you set or weigh for the next one. The steppers on the recipe's card come next
  (#1494).
- **Change a recipe's dose on its card** — a recipe that pulls one shot has a
  dose stepper on Brew, with what it makes beside it: 20 g on an 18 g, 36 g
  recipe makes 40 g. "Keep 36 g" keeps the yield. Tap the Shot row for the yield,
  or the Steam row for the milk once the recipe has started. What you changed is
  copper, it lasts for this cup, and it locks when the shot starts. Save on the
  Done card puts it on the recipe, or on your own copy of a built-in one. The
  "This cup" chip is now on the dose's own row, or in the recipe's header on a
  wide screen, so nothing moves under your finger. Web (#1494).
- **Quick Controls' yield dot on Android** — the dot by Yield, on tablet and
  phone, turns the weight target off for the profile in use and back on with
  another profile, as on the web. Stop on weight, the setting, stays as it is
  (#601).
- **Flush temperature in the phone's Quick Controls** — Flush has its own cell
  with Time and Temp; Pre-inf is now beside Brew temp (#601). Android.
- **Two actions web was missing** — a recipe with machine steps can be duplicated from its ⋮ menu, and an uploaded shot with a public page offers "View on Visualizer" beside "Share link". Web.
- **Containers, on Android** — save what you weigh in (a dosing cup, a milk
  jug, a glass) with its empty weight under Devices, and Brew and Devices show
  what's in it instead of the gross weight, with the container's name beside it
  (#670). Two that weigh nearly the same read "Tall glass · or Mug?", and a tap
  switches. Press and hold a weight to pick a container yourself, tap it to
  tare. Lift the container and its weight is held until it's back. Containers
  are in backups. Android.
- **Back up a device with only containers or grinders** — it said "Nothing to
  back up yet" (#670). Android.
- **Containers, on web** — save what you weigh in (a dosing cup, a milk jug, a
  glass) with its empty weight under Devices, and Brew and Devices show what's
  in it instead of the gross weight: "112.0 g milk", with the container's name
  beside it (#670). Two that weigh nearly the same read "Tall glass · or
  Mug?", and a tap switches. Press and hold a weight to pick a container
  yourself, tap it to tare. Lift the container and its weight is held until
  it's back. Containers are in backups. Web.
- **Containers on a paired phone or tablet** — a remote shows the container on
  the hub's scales, the net weight and what's in it, so Yield and Ratio leave
  the container out there too. Hold the weight or tap the container's name to
  pick another of the hub's containers, or none, except during a shot or hot
  water. Adding and editing them stays on the hub (#677).
- **TDS on a shot** — type what a refractometer read on a shot's page, and
  Crema shows the extraction. It is worked out again when the TDS, dose or
  yield changes, and an edit reaches Visualizer (#767). Android.
- **TDS on a shot** — type what a refractometer read on a shot's page, and
  Crema shows the extraction. It is worked out again when the TDS, dose or
  yield changes, and an edit reaches Visualizer (#767). Web.
- **Settings › Notifications** — a switch for Crema's own notifications and
  one for Background wake updates (waking, couldn't reach, still awake). Each
  kind is its own Android notification channel, and one you block in
  Android's settings shows as off here. While Android isn't letting Crema
  post, the switches are greyed out and an Allow button asks again. The
  ongoing notice shown while Crema keeps your DE1 connected in the background
  always shows, silently. Android.
- **A classic DE1 wakes on its schedule with Crema closed** — with exact
  alarms allowed, a wake time starts Crema in the background, wakes the DE1
  if it is asleep, and Sleep after puts it back to sleep. The alarm wakes
  only the DE1 it was set for, only for the schedule as it was when it was
  set, and never over a Wake or Sleep asked since; each wake time fires at
  most once, even across a restart. If Crema is closed before a wake nobody
  used is put back to sleep, a backup alarm sleeps the DE1 once the
  unattended limit runs out. The notification offers Turn off schedule,
  which works even while Crema is still starting. Without exact alarms the
  schedule wakes the DE1 only while Crema is open, and Settings says so. A
  remote never sets the alarm; its hub does (#823). Android.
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
- **Home-screen widget** — the DE1's state, the group's temperature, the time
  to ready while it heats, and your next or last shot, at 2×1, 2×2 and 4×2. A
  running shot shows its time and weight. With no news for 3 minutes it says
  how old it is instead of showing live values. A tap opens Brew or the shot
  in History. Android (#824).
- **Shot done and Descale due notifications** — when a shot finishes while
  Crema is in the background, a notification shows its weight, time and
  profile; tap it to open the shot in History, or put the DE1 to sleep from
  it. Descale due shows once when the water since the last descale passes
  your interval, and opens Water & maintenance. Each has its own switch in
  Settings › Notifications (#825). Android.
- **Home automation over MQTT on Android** — Settings › Sharing › Home
  automation publishes the DE1 to your own MQTT broker. Crema looks for the
  broker and for Home Assistant on your Wi-Fi, and can make the broker password,
  which stays sealed on this device. It connects in the clear or over TLS: a
  self-signed certificate is used only once you confirm its fingerprint, and a
  changed one asks again. Commands from your hub (wake and sleep) are
  off until you turn them on. Android.
- **Each finished shot over MQTT, on Android too** — Home automation publishes
  a shot as it ends, to `…/shot` and Home Assistant's "Shot" event: yield, dose,
  ratio, time, why it stopped, and the bean and profile names if you include
  them. The web app's now has the bean and the stop reason too. A shot that ends
  while the broker is away isn't sent later. Both apps.
- The core now supplies shared machine-status and active-bag text for the Android and web screensavers.
- **Headlines on the screensaver** — Wikipedia's "In the news" and up to 5 RSS,
  Atom or JSON feeds you add, 1 to 3 at a time, each with its source. Off by
  default, in Settings › Screensaver. This device reads each feed directly,
  over https only, and reads no images or articles. Your feeds are in backups (#830).
  Android.
- **Weather on the screensaver** — a row with the temperature, the conditions
  and today's high and low, for a place you type. Off until you set one, in
  Settings › Screensaver. From Open-Meteo.com, which gets only the name you
  search for and then the place's position, rounded to about 1 km (#830).
  Android.
- Android's screensaver can now show a live folder of photos, one-time copies from the system photo picker (including Google Photos), or a nearly black display. Choose sources, fit, interval, brightness and night hours in Display settings. The saver shows the shared machine status and optional bean and last-shot overlays. Photos and folder access stay on the device, outside backups. The existing screen-off and machine wake behavior is unchanged.
- While a recipe is armed or running with a Hot water step next, the DE1's hot water pours that step's amount and temperature. The pour counts for the step, and your own hot-water settings come back after it.
- While a recipe is armed or running, Crema loads its next Shot step's profile on the DE1 with the step's dose, yield, temperature and pre-infusion; your Quick Controls changes still go on top, and belong to that shot only. The step runs the profile as it was when you armed the recipe, even if you edit it meanwhile. Picking another profile ends the recipe as partial ("The DE1's profile was changed elsewhere"). Reopening Crema with a recipe in progress uploads nothing until you change something or start a shot.
- Recipes can be armed from Home Assistant, MQTT or the widget without ever starting the machine, and the recipe runner's Start button starts a step's shot or hot water, the same as the app's own Coffee button. Steam is still started on the machine.
- Skip, End, Pause and Resume now work on a recipe's shot and water steps, and a recipe left waiting on one of them times out after 20 minutes, as it does on its other steps.
- On web, behind the new-recipes switch, a recipe's shot or water step has its own Start: a shot starts on the profile saved with the recipe, never while the DE1 is busy or the recipe is paused, and that profile becomes the selected one. Skip, End, Pause and Resume work on those steps too.
- **Screensaver on the web** — after Display › Screensaver after (30 min by
  default) without a touch, Crema shows a clock, your photos or a black
  screen, with the machine, bean and last-shot lines in a corner, and dims to
  a clock during night hours. A recipe run, a shot or a firmware update keeps
  it off. Only a tap dismisses it; a drag doesn't. With "Wake machine with
  screensaver" on, that tap also wakes the DE1, but only when Crema's own idle
  timer put it to sleep. Photos come from a linked folder where the browser
  allows it, or from an imported copy, and stay on the device. Keep screen
  awake gains "Until the screensaver starts". Web.
- **Recipes › the one recipe editor** — behind the new-recipes switch: one
  editor for every recipe, with a Hand brew group, steps you add, move and
  remove (with Undo), what it's usually made with, and details. New recipe
  starts by hand or from a drink. History can save a shot or a brew as a
  recipe (its targets, not what was poured), and its All · Shots · Recipes
  chips sort them. Share sends a `.crema-recipe.json` file that another
  Crema imports as a new recipe. Web.
- **Library › Import** — importing a profile in Chrome did nothing; it works
  again. Web.
- **Steam and Stop in the calibration sheet** — a button next to Time starts and
  stops the steam while the sheet covers Brew's own buttons (#848). It isn't
  there on a DE1 with group-head controls: use those. Android.
- **Steam from milk weight, on Android** — put a weighed jug of milk on the
  scale and Crema sets the steam time for it (#848). Steam one jug to calibrate,
  and the app works out other amounts. If it can't set a time, Brew says why
  and your own time stays. While steaming, −5 s stops it sooner, and Top up 5 s
  adds a little afterwards. Learn from my stops, off by default, uses the times
  you stop at yourself. A remote shows the hub's time. Turn it off under
  Settings › Brew defaults. Android.
- **Web:** Calibrate steam has its own Steam button, which turns into Stop while it steams. It shows only on a DE1 without group head controls, and waits until the DE1 is at rest. (#848)
- **Web:** steam time from milk weight on Brew. Weigh milk in a saved jug and Brew shows the steam time it set, or why it didn't. While steaming, −5 s stops it sooner; after it, Top up 5 s gives a little more. Calibrate steam teaches Crema your DE1's times, from Brew, Quick Controls or Settings. Learn from my stops, off at first, also adds the time when you stop weighed milk early. (#848)
- **A recipe's Steam step sets your DE1** — while a recipe is armed or
  running with a Steam step to do, the DE1 steams for that step's time. Once
  the recipe starts, the step's steam temperature is set and steam eco stays
  off until you have steamed. Steam that you turned off stays off. Steaming
  now ticks the step off, and your own steam time and temperature come back
  after it (#855). Android and web.
- **A recipe's shot shows on the espresso page** — while a Shot step runs, Brew has
  the same timer, readouts, stop conditions and live chart as any espresso, with
  the recipe's steps beside them and the step's own targets. On a tablet the
  curve stays until the recipe ends (#856). Android.
- **Milk drinks on Android** — New recipe in the Library now starts a hand brew,
  a drink or a blank recipe, with White Americano, Cortado, Flat white,
  Cappuccino, Latte, Hot chocolate and Babyccino among the drinks, and any
  recipe can have a Steam step: by milk (grams, milk type, finish and jug) or
  for a time. On Brew, the step shows the milk to pour, sets the steam time
  from what you poured, and steams when you press Start steam, or Steam on the
  group head, never on its own. −5 s, Stop and Top up work as they do on Brew
  (#856).
- **Milk drinks on the web** — New recipe now starts White Americano, Cortado,
  Flat white, Cappuccino, Latte, Hot chocolate and Babyccino, and any recipe
  can have a Steam step: by milk (grams, milk type, finish and jug) or for a
  time. On Brew, the step shows the milk to pour, sets the steam time from
  what you poured, and steams when you press Start steam, or Steam on the
  group head, never on its own. −5 s, Stop and Top up work as they do on Brew
  (#856).
- **Stop steam with a milk probe (alpha)** — Devices has a Milk probe tab that
  connects a Decent Temp or a MEATER; a Bengle's own probe is found by itself.
  The first time one reads, Crema asks whether it may stop the steam. If you say
  yes, the Steam card's time becomes Stop at, the milk's temperature leads while
  you steam, and the steam timer stays on behind it. Say no, or turn it off
  later with the dot on the Steam card, and it only shows the temperature. On a
  DE1 that steams only from its group head Crema says "Stop now" and you stop
  it. Nobody has tried this on a real probe yet, so stay by the machine (#857).
  Android.
- **Stop steam with a milk probe (alpha)** — Devices has a Milk probe tab that
  connects a Decent Temp or a MEATER; a Bengle's own probe is found by itself.
  The first time one reads, Crema asks whether it may stop the steam. If you say
  yes, the Steam card's time becomes Stop at, the milk's temperature leads while
  you steam, and the steam timer stays on behind it. Say no, or turn it off
  later with the dot on the Steam card, and it only shows the temperature. On a
  DE1 that steams only from its group head Crema says "Stop now" and you stop
  it. Nobody has tried this on a real probe yet, so stay by the machine (#857).
  Web.
- **Your tablet's recipes on a paired phone** — a phone or tablet paired as
  a remote now lists the recipes of the device that holds the DE1 in
  Brew's picker. Picking one gets it ready there without starting the
  machine, and Brew on the remote follows the recipe step by step. A pick
  never ends a recipe in progress. The remote's own recipes stay in its
  Library and come back to Brew once it is unpaired (#859). Android.
- **The shot history comes back by itself** when it couldn't be opened (#860).
  While Crema is in front it tries again after 15 seconds, after 30, then every
  minute, but not while the machine runs. Once it opens, waiting shots go in and
  recipes run again without a restart, also after you recover a lost history.
  Android.
- **Try again for a history move that didn't finish.** Settings → Storage and
  backups now has the button for both halves of the move, and recipes run as
  soon as it is done (#860). Android.
- **"Update Crema"** is what the banner says when a newer version wrote the shot
  history, instead of offering to try again (#860). Android.
- **Move the tablet's recipe on from a paired phone** — while the device that
  holds the DE1 makes a recipe, a remote now has its buttons too: Start,
  Next, Skip, Back, Redo, Mark done and End. Each tap is for the step you see.
  If the recipe has moved on since, or the tap arrives more than 3 seconds
  late, nothing happens and the remote says why (#860). Android.
- **A remote keeps its copies of the hub's recipe runs** — on a phone or
  tablet paired to the Crema that runs the DE1, a recipe's shot names the
  hub's run and step it was pulled for, as they were when the shot started,
  and History keeps the run once the hub ends it, linked to those shots.
  A run this device saw none of the shots of gets no entry (#860). Android.
- **Picking a recipe sets your grinder (web)** — if the recipe keeps settings for the grinder you have selected, Crema sends them when you pick it, and a message at the bottom of Brew says what changed, with Undo. If they can't be sent, or have to wait, the message says why, and you can still brew. The switch in Devices › Grinder now covers bags and recipes. Not tested on a real grinder yet.
- **Grinder settings in recipes (Android)** — with a Motto 80, the recipe editor has a preset, a grind speed and a feed speed for it. Picking the recipe, here or on a paired remote, sends them, and a message at the bottom of Brew says what changed, with Undo, or why they wait or weren't sent. The switch in Devices › Grinder now covers bags and recipes. Settings for a grinder Crema can't set, from a shared recipe, show as a line with Clear. Not tested on a real grinder yet.
- **Grinder settings in a recipe (web)** — with a Motto 80, the recipe editor
  has a preset, a grind speed and a feed speed for it. “Use the grinder's
  current settings” fills them in while it is connected. Settings for a
  grinder Crema can't set, from a shared recipe, show as a line with Clear.
- **See what a recipe file brings before you import it** — the import sheet
  lists each part of the file and what becomes of it here: which profile,
  coffee, grinder and container of yours it matched, what is added, and what is
  left out. Where it can't tell which of yours is meant, it asks. A name you
  already have gets “(2)”. Nothing is written until you import.
- **Recipes Crema can't make yet are listed** — an xBloom recipe, or one from a
  newer Crema, now has a card in the Library that says why, and can be deleted.
  On Android such a recipe can be imported now.
- **Fewer doubled profiles on import (Android)** — a file from another app that
  uses a profile Crema ships with now finds it instead of adding a copy.
- **Share a recipe with decaid or Decenza (Android)** — Share… in the recipe
  editor or a recipe's ⋯ menu opens a sheet: pick Crema, decaid or Decenza, see
  what the file holds and what it leaves out, then copy, save or share it. A
  shared recipe now names its grinder and containers too.
- **A recipe file that is too large is turned away sooner (Android)** — Crema
  stops reading just past 1 MiB; it used to read the whole file first.
- **Share a recipe with decaid or Decenza (web)** — Share… in the recipe editor
  or a recipe's ⋯ menu opens a sheet: pick Crema, decaid or Decenza, see what
  the file holds and what it leaves out, then copy, save or share it. A shared
  recipe now names its containers too.
- **A recipe file that is too large is turned away unread (web)** — over 1 MiB,
  it used to be read whole first.
- **Update a recipe from a cup** — in History, a shot or brew made from one of
  your recipes offers "Update … from this" in its menu: it lists what that cup
  did differently, and changes only what you tick, with Undo (#863). Android.
- **Update a recipe from a cup** — in History, a shot or brew made from one of
  your recipes offers "Update … from this": it lists what that cup did
  differently, and changes only what you tick, with Undo (#863). Web.
- **Firmware 1359 in the DE1 updater** — a pre-release Decent made for the
  Decenza app, for hot water right after a shot on a DE1 that otherwise needs a
  press at the group head. It has its own channel, "Nightly (Decenza)", and is
  listed only while it is newer than every build Crema knows on Decent's
  channels. Crema never picks it for you, and downloads it from Decenza's GitHub
  when you do. The updater also no longer opens with an older build selected
  when yours is newer than all of Decent's, or not read yet. On 1359 or newer, a recipe's Water
  step and Settings say that hot water starts at once right after a shot (#864).
  Android and web.
- **Hot water after the shot** — a recipe with a hot water step right after its
  shot can start the water by itself, a few seconds after the shot, for an
  Americano in one tap (#864). Off by default. Android nightlies offer it for
  trying on a real DE1, in Settings under Brew defaults, with a trial delay and
  a log under Advanced; other builds offer it once a kind of DE1 has passed
  that test.
- **Pick a recipe from Home Assistant** — with MQTT on and commands allowed,
  Home Assistant gets a menu of your pinned recipes that use the DE1. Picking
  one gets it ready on Brew, as on a paired phone, and nothing pours until you
  start it: the card says "Armed over MQTT", with an Undo. New sensors show
  the recipe and its step, and an event says when one finished, ended early or
  was refused, for your automations. Plain MQTT: `recipe/set` (#865). Android
  and web.
- **Recipes on the home-screen widget** — Ready names the recipe on Brew and
  its next step, a flow says which step of the recipe it is, and a step done
  by hand shows with the recipe's clock (#865). It only shows them: the widget
  arms and starts nothing. Android.
- **Weight during a recipe** — a recipe brewed by hand shows the scale's live
  weight and flow against the step's target, as on web (#877). Android.
- **Hand brews on the dose scale** — a recipe with no machine steps can weigh
  on the dose scale, so the brew scale can stay on the machine. Choose it under
  Steps in the recipe editor; each recipe remembers its choice. The brew starts
  when you tap Start, and Crema says so if that scale drops or comes back at
  zero mid-brew (#877). Android.
- **Hand brews on the dose scale** — a recipe with no machine steps can weigh
  on the dose scale, so the brew scale can stay on the machine. Choose it under
  Steps in the recipe editor; each recipe remembers its choice. The brew starts
  when you tap Start, and Crema says so if that scale drops or comes back at
  zero mid-brew (#877). Web.
- **Temperature and pressure calibration on Android** — Settings ›
  Calibration shows the in-use and factory values read from the DE1 and
  applies a new calibration after you type the sensor's name, as web does,
  with the same checks and messages (#631). The placeholder offset and
  re-zero rows are gone.
- **Replayable captures on Android** — each shot now keeps its raw
  Bluetooth bytes, as web does. A shot's menu offers "Download replayable
  capture" (greyed out when the shot has none), and History › Export offers
  "Replayable captures (.zip)". "Captures kept" decides how many stay,
  pinned shots always kept; deleting a shot or Erase all removes its
  capture (#645).
- Android: with the recipe boot on, recipes open in the step editor: add,
  reorder and remove steps (with Undo), set each step's target, time and
  shot settings, and see what blocks a run or a save on its row. Shots,
  hand brews and recipe runs can be saved as a recipe, choosing which parts
  to keep. A recipe can be shared as a Crema recipe file and a recipe file
  imported into the Library. History gains All, Shots and Recipes chips.
- Stage Android's local recipe-capture receipt journal and atomic bag-effect marker; the new capture path remains disabled until the existing library and history row readers share its writer boundary.
- Stage Android's native recipe history reader, lossless portable row export, ordinary flat-write guard, and ordered native handoff consumer. Recipe capture remains inactive pending the complete UI/library writer and Undo integration.
- Stage Android’s reviewed local runner-action and rowless-loss capture delivery, including authoritative linked-group evidence for terminal MarkDone, behind the explicit synthetic recipe route.
- Stage Android’s local recipe capture UI writer cut, marker-preserving library edits, canonical native history annotations, and opaque-handle Keep/recovery behind a non-default synthetic test route.
- **Brew shows what your weighed beans change before you start, on Android too** — a hand brew's card says how much coffee you weighed, and lists the pours for that amount.
- **Tag shots on Android** — History's shot detail has a Tags field on tablet
  and phone, as on web: add, remove, and pick from the tags on your other
  shots. Edits go to Visualizer the same way web sends them, on Premium,
  without undoing a tag changed on the website (#626).
- **Webhooks on Android** — Settings › Advanced › Webhooks has the send
  switch, a URL field, the five event switches and Send test (#661). The URL
  is checked by the same rule as on web, and a refused URL shows why. Send
  test shows the server's answer. Only the device holding the DE1 sends; a
  paired remote shows "Set on ‹hub›".
- **Bookoo Mini 1.5.1: power on** — the scale's settings now have long press or
  short press to turn it on. Android and web.
- **Bookoo Ultra 4.0.5: modes and auto-stop** — turn weight, flow rate, ratio
  and ESP auto on or off on the scale, and see its own auto-stop settings
  instead of an empty choice. Android and web.
- **Older Bookoo firmware** — one line in the scale's settings says what the
  newer firmware adds and that the BOOKOO N app updates it. Android and web.
- **A Bookoo can show the shot time in any starting mode**: with the new "Shot timer on the scale" setting, a shot that starts in a mode without a timer switches the scale to one that has it: Timer on a Mini, Flow rate or Ratio on an Ultra from 4.0.5. The scale stays in that mode. Off by default. Android and web. (#1513)
- **Coffee and Beans in "Usually holds"** — a container can be set to usually
  hold coffee or beans, next to milk and water. Android and web.
- **Descale says when the steam boiler is cool enough** — the DE1's steam
  boiler should be below 60 °C before a descale. The question before a
  descale now says to wait while it is hotter, with the minutes left once it
  has cooled for a while. You can still start anyway.
- **Crema can zero the dose scale for a dosing cup**: with the new "Tare a dosing cup" setting, the dose scale is tared once when Crema recognizes an empty dosing cup on it, so its own screen shows the beans alone. The dose Crema takes is the same either way. Off by default. Android and web. (#1526)
- **Dose scale on Brew** — Brew's weight tile follows the dose scale
  until the shot, the cup during it and its result after (#665). The Dose
  stepper shows a Weighed or Typed badge and what the dose scale is doing,
  with Pause following. With one scale, a steady cup-scale weight in the
  dose range offers "Use as dose"; with the cup scale gone, "Use as cup
  scale". Android.
- **Dose scale buttons and battery** — the Dose scale card shows its
  battery, and Buttons › Open sets what each button on the dose scale does
  (#665), apart from the same model's buttons as the cup scale. The shot's
  start and stop are never offered there. Android.
- **Dose scale in Devices** — connect a second scale beside the grinder
  (#665). Its card shows the live weight, Tare, what the dose follow is
  doing and what its buttons do, with "Fill Brew's dose" and Disconnect. A
  new scale beside the cup scale asks which one weighs the dose, and Swap
  roles trades them. Android.
- Diagnostics show what happens on the dose scale: each tare Crema sends and whether it landed, a zero the scale took by itself, the scale's mode, and the containers recognized.
- The dose scale now shows its own settings on Devices › Scale, as the brew scale does: anti-mistouch, display mode or the modes it offers, auto-sleep, beeper volume, power on, and what newer firmware adds. A Bookoo in Auto may zero your beans, so Crema says so there, and "Avoid Auto when dosing" (off by default) switches it to another mode when it connects.
- **Duplicate roaster on Android** — a roaster's menu (tablet) and editor
  (phone) offer Duplicate, as web's roaster menu does. Both shells make the
  copy the same way: "Name (copy)", then "(copy 2)"…, with no merge link or
  Visualizer id, and its bags stay on the original (#635).
- **Grind too fine at the pressure limit** — a shot's quality card now also
  says the grind is too fine when a flow step ran more than 10% under its flow
  goal with the pressure at the step's limit for at least half the time. The
  puck held the flow back, and such a shot could be called clean before.
  Shots saved without their profile, or with no limit on the step, read as
  before. Android and web.
  Six built-in profiles no longer get any grind verdict, since their flow goal
  isn't a target: Advanced spring lever, Weiss advanced spring lever, Blooming
  Allongé, Rao Allongé, TurboBloom and TurboTurbo, and copies whose name
  starts with one of these.
- **Bag settings on the grinder** — a saved grind can carry the grinder's
  preset, grind speed and feed speed (Motto 80), set in the bag editor or
  taken from the connected grinder, and Brew's Save stores what the grinder
  is set to. Picking the bag sets the grinder, with the outcome and an Undo
  under Brew's Dose | Grind. Devices › Grinder's "Apply bag settings to the
  grinder" turns it off (#843). Android and web.
- **Coffee drinks in the library** — Espresso, Americano, Flat white, Latte,
  Tea, Affogato, Mocha, Espresso tonic and nine more are ready to make from the
  library and Brew's picker, each with its own icon and a line on what it is.
  Their shot uses the profile linked to your bag, else the one selected on
  Brew. Brew shows which before you start, and it follows if you pick another
  bag before then. Duplicate one to change it, or hide the ones you don't
  make. A copy saved while the drink is being made is kept for later: the
  drink goes on (#1488). Web and Android.
- **Crema says when a command was lost** — if a device loses its connection, or
  doesn't answer, as a start, a stop, a tare, a timer command or a setting kept
  only on that device is on its way, a message says that it wasn't sent, or may
  not have arrived. Remotes show it too, except for those settings. For a stop,
  it says to use the machine. Android.
- **A hand brew uses the beans you weighed** — on the dose scale, the weight becomes this cup's dose for an armed recipe, and locks when the brew starts. When the recipe's water is a ratio, the water and the pours follow it. In a recipe with two shots, each shot runs its own dose unless you weigh again.
- Every recipe card in the Library has a star, as profile and bean cards do. It
  works on the built-in recipes too, without making a copy: their favorites are
  kept on the device and in full backups, and a favorite drink that uses the
  DE1 is in Home Assistant's recipe menu.
- **A clearer Brew page for recipes** — one card leads: what to do now, one
  big number against its target, and what moves it on, with one big button
  under it. Before you start, a recipe's shot looks like a profile's, with
  its curve, dose and yield. Hot water now shows how much is in the cup,
  measured by the scale or marked "about" when it's an estimate, with or
  without a recipe, and on remotes too (#1492). Android.
- **A recipe on Brew looks like the rest of Brew** — a picked recipe has the
  profile page's ready card and planned curve, with its steps under it, and
  stays on the same page to the finished cup. One card on top says what to do
  now, how far along it is and what makes it move on; finished steps show what
  was recorded. The big button is Next on a step you do by hand, and a double
  tap on it never starts the machine (#1495). Web.
- **Hot water shows how much has poured** — "62 of 109 g" as it runs, with a
  recipe or without, and "about" with a line saying why when the scale's
  weight can't be used (#1495). Web.
- Recipe run history preserves its frozen detail and unknown fields in portable backups; restoring an older backup cannot reattach a shot explicitly detached from a run.
- The dose scale has Beep and Power off when the scale takes them (Decent Scale, Eureka Precisa, Solo Barista). On the web it also shows its battery, and you choose what its buttons do, as on Android.
- Android: Power off for the brew scale, and the display unit (g or oz) shown for a Decent Scale. You change it in Settings, Display.
- The Atomheart Eclair's own timer shows on Devices › Scale, with start, stop and reset.
- Each scale Crema can turn off has a new setting, "Turn the scale off when the DE1 sleeps". It is off by default, and separate for the brew scale and the dose scale. Turn the scale on again and Crema reconnects to it.
- The battery of a Decent Scale, a Skale II and an Atomax Eureka Precisa shows like the other scales'. On the web, a scale you allowed before this version may need choosing again in the browser first.
- **Tares and stuck scale readings in the diagnostics** — the log says why each
  tare was sent and whether it was seen landing, and when the scale's reading
  stops moving while water flows or a tare waits. Android keeps it with the last
  shot's record. Android and web.
- **A paired phone shows the hub's machine schedule** — Machine sleep on a
  remote reads the hub's wake and sleep times, "set on ‹hub›", and never
  arms a schedule of its own; a hub too old to send it shows only
  "Set on ‹hub›" (#678).
- **Brew with an earlier shot behind the graph** — tap "Use this" on a shot in
  History and it's drawn faint behind the live graph the next time you brew
  that coffee with that profile, so you can follow it. The new setting
  "Behind the graph", in Settings and on the label above the graph, switches
  between your shot to match, the last shot and nothing. It starts on
  nothing. Android and web.
- History has a Steps card: what ended each step of a shot (the pressure or flow it reached, its full time, the weight, or your stop), how long it ran, and its average pressure and flow. The Phase card says the same during a shot, and the History graph can show where each step began: tap Steps in its legend.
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
- **Ratio and dose bounds in the profile editor** — the `1:x` input stops
  at 1:20 (a filter's 1:17 fits), so a mistyped ratio can't ask for a
  3 kg cup; the dose stays 5–30 g. Android and web take both from the core.
- **This cup's Undo lasts 30 s** — or until the next change or shot,
  whichever comes first.
- **Filter ratios in Quick Controls**: the `1:x` stepper reaches 1:20, and one
  step from a filter's 1:17 or 255 g moves one step. Switching a big ratio to
  grams keeps the ratio instead of cutting the shot to 150 g.
- After you tap Wake, the button says "Waking…" until the DE1 is awake.
- **Drinks and mixed recipes can be brewed on the web** — on the recipe boot,
  as on Android, a recipe with a machine step or tea is listed in Brew's
  recipe pickers with its method's mark and its steps, and its Library card
  has Make it now. Start runs its first machine step through the core. Its
  card has the same shape as the other recipes, with no "Steps" label, and
  Brew's Edit recipe opens it in the recipe editor. The ready card says
  "Pour to start" only when the first step is a pour, never for a Shot.
- **Brew follows the dose scale, on web** — with a dose scale, Brew's one
  weight tile shows the dose being weighed, then "18.1 g weighed"; during the
  shot it switches to the cup, and after it goes back to the dose once the
  cup comes off or 30 s pass (#666). The Dose stepper shows what the dose
  scale is doing ("weighing… · 14.2 g · holds when steady", "used by the
  7:41 shot · weigh again") while keeping its own value, with Pause and
  Resume following. With one scale, a steady
  realistic dose on the cup scale is offered: "Use 18.3 g as dose". If the
  cup scale drops, "Use ‹name› as cup scale" swaps the roles. Web.
- **Dose scale in Devices, on web** — connect a second scale beside the
  grinder (#666). Its card shows the live weight, Tare, what the dose follow
  is doing and what its buttons do, with "Fill Brew's dose" and Disconnect.
  A new scale beside the cup scale asks which one weighs the dose, and Swap
  roles trades them. The rail shows Cup and Dose. Where the browser can't
  reconnect by itself, Devices offers Reconnect for each. Web.
- **Crema says when a command was lost, on web too** — if a device loses its
  connection, or doesn't answer, as a start, a stop, a tare, a timer command or a
  setting kept only on that device is on its way, a message says that it wasn't
  sent, or may not have arrived. For a stop, it says to use the machine. Web.
- **Home automation over MQTT on the web** — Settings › Sharing › Home
  automation publishes the DE1 to your own MQTT broker on this Wi-Fi while the
  tab is open, over the broker's WebSocket port. Home Assistant finds the DE1
  by itself; openHAB, Node-RED and others read the same topics. Crema can make
  the broker password, which stays in this tab unless you choose Remember.
  Commands from your hub (wake and sleep) are off until you turn them on, and are
  never run while a shot pours. A DE1 your hub woke goes back to sleep after two
  hours unused, even with "Sleep after" set to Never. Web.
- **Brew shows what your weighed beans change before you start** — on the web, a hand brew's card says how much coffee you weighed, and lists the pours for that amount.
- **Where a shot's dose came from, on web** — shot detail says "18.1 g ·
  weighed on Lunar", "18.0 g · typed" or "18.0 g · from profile" (#666).
  A machine shot's dose can now be edited: it becomes typed, keeps what was
  weighed ("18.4 g · typed (weighed 18.1 g)"), and the bag's remaining
  weight follows. Web.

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
- **A recipe's steam time holds over a dropped connection** — a time you typed
  on the Steam card stays when the DE1's or the scale's connection drops and
  comes back with the same jug still standing there. And a second drink no
  longer takes the first drink's jug for its own milk after the DE1's
  connection drops (#1207). Android and web.
- **Pick something else between the steps of a recipe** — another recipe, a
  profile or a profile from the library now ends the recipe and is picked, with
  Undo for what was selected before. The ended recipe stays in History. Make
  again does the same. While a shot, steam, hot water or the hand-step clock
  runs, every pick says what to finish first, a bag or a grinder too (#1226).
  Android.
- A recipe that was ready to start no longer starts when you pour after you
  picked another one (#1226). Android.
- **A recipe file can't set what the editor wouldn't** — importing a recipe
  keeps its steps, and any profile it brings, inside the ranges the editors
  take: a 121 s steam becomes 120 s, a 110 °C profile step 105 °C. The preview
  lists each change with the old and the new value. A profile you already have
  is found as the file has it and used as it is.
- **The recipe editors take the same ranges on web and Android** — and a value
  sent to the machine stops where the machine's own controls do: a shot's dose
  5–30 g, a Water step 20–250 g or up to 6 × the shot. A saved recipe outside
  them keeps its values, and opening a field without changing it no longer
  changes it. A saved dose above 30 g says "Runs as 30 g", as the shot does.
- **A Water step stops where the machine does** — "× the shot" goes up to
  what reaches 250 g after the shot before it (4.1 × after a 60 g shot), and
  an import fits it the same way. A step past it, after its shot was raised,
  keeps its value and says "Runs as 250 g". An imported temperature offset
  stops where its profile still runs, and the preview says so. On Android, a
  typed minus sign is kept.
- **Shot history is stored in one format** — at the first launch after the
  update, Crema rewrites your saved shots in the format its core uses, and
  keeps the old file as a copy. Every edit you can make to a shot today works
  as before, and backups made before the update restore after it (#1262).
  Android.
- **Brew's Coffee button wakes a sleeping DE1** — while the machine is asleep
  the button shows Wake, and one tap wakes it so it starts heating. It no
  longer asks for a scale first (#1299). Android and web.
- **Estimated weights** show only "est." beside the number, without the "≈"
  before it: Brew's weight card and History (#1300). Android and web.
- **A tab still running an older Crema counts as another tab** — after an
  update, a tab left open on the version before it keeps a new one from
  starting until you close or reload it, so the two can't save over each other.
  A browser without Web Locks can't tell that a second tab is open: use one tab
  there. Web.
- **Crema runs in one tab** — a second tab or window of the same browser now
  says that Crema is open in another one, with a Try again button, and reads
  and saves nothing. It never takes over from the first, which may be running
  a shot: use that tab, or close it. Web.
- **Time to ready** — counts down smoothly, a second at a time, to the point
  where the machine really says Ready (on a DE1 about 10 °C under its target),
  and is close from the first seconds. For a machine that heats clearly slower
  or faster than usual, it goes by that machine's earlier warm-ups (#1485).
  Android and web.
- **The phone's Quick Controls with a recipe** — hidden while a recipe is
  picked, as on the tablet, unless the recipe has a Steam step to come (#601).
  Android.
- **Log a brew and your own methods ask before you lose what you typed** — on
  the web, closing either dialog after a change now asks first, as on Android.
  And leaving a new recipe that is still empty no longer asks (#602). Web.
- **Discarding unsaved edits and setting the mains frequency no longer look
  destructive** — their confirm buttons are no longer red, as on the web. The
  frequency still asks you to type the value; the mains voltage confirm stays
  red, since a wrong voltage can damage the heater (#602). Android.
- **A scale button no longer starts a shot while a recipe is picked** — with a
  recipe on Brew, a button set to Start / stop shot now says "A recipe is
  picked · Pick a profile to start a shot", as Brew shows no Coffee button
  there. It still stops a shot (#700). Android, web.
- **History says when the scale's button stopped a shot** — "Stopped with the
  scale button" in the shot's details, as the Last shot card says (#700).
  Android, web.
- **Fewer scale-button messages on remotes** — a remote now hears only of a
  press that started or stopped the machine, woke it or put it to sleep; not of
  a tare, the scale's timer, Next step or a press that did nothing (#700).
  Android.
- **The scale's timer button follows the shot** — with a button set to Scale
  timer start / stop, a press during a shot now stops the scale's timer, and a
  press after a shot resets and starts it. It used to restart the timer during
  a shot, and could need two presses after one. Skale II and Decent scales
  (#700). Android, web.
- Use one core recipe runner for guided brews and keep the user's session state together across DE1 reconnects.
- **Profiles is now the Library, with your recipes first** — the page opens
  on Recipes, then Profiles, with All · Recipes · Profiles chips, and Brew's
  picker lists Recipes before Profiles. Your guided brews move into the new
  recipe library on first open, with nothing removed; a one-time notice says
  what changed (#844). Web.
- **Library on Android** — the Profiles page is now the Library, with All,
  Recipes and Profiles sections and your recipes first, and Brew's picker
  lists Recipes, then Profiles. Guided brews move into the new recipe library
  once, with a notice that says what changed (#846). Android.
- **Steam time goes up to 2 minutes** — the Steam time stepper now reaches
  120 s instead of 60 s, for a big jug of milk; the 5 to 30 s chips stay.
  This is the first part of setting the steam time from the weight of the
  milk: Crema can now work out the time from a calibration on each DE1 and
  set it while the machine is idle, never during steaming. A new steam time
  you set while the DE1 is asleep or steaming now reaches it once it is idle.
  The Steam card and the calibration sheet that use it come in a later
  release (#847). Android and web.
- **A Bengle's milk-probe target is cleared when Crema connects** — a target
  another app left in the machine no longer stops a steam Crema didn't set it
  for (#852). Android and web.
- **Web: a recipe's shot looks like any other shot** — while a recipe's shot
  runs, Brew shows the timer, readouts and live chart where they always are,
  with the recipe's steps beside them. On a wide screen the finished curve stays
  until the recipe ends.
- **A recipe's Steam step never steams for other milk** — with under 50 g on
  the scale, or more than the jug holds, the DE1 steams for the step's own
  seconds, or your steam time (at most 120 s), instead of the time for the recipe's grams. It
  is set again as soon as you pour a usable amount. If the DE1's connection
  drops while it purges the wand, the gap no longer ticks the step off
  (#856). Android and web.
- **Recipes stay in sight when the shot history can't be opened** (#860). You can
  pick and edit them, but not start one, and Brew says why. Before, Crema went
  back to the old guided brew. Espresso works as usual. Android.
- **A phone that pairs in the middle of a recipe shows the hub's right away**
  — its own recipe steps aside, with its screen hold and picker lock, and
  comes back when you unpair, as it would after a restart. After unpairing,
  your own recipes work without restarting Crema (#860). Android.
- **A replay no longer runs the old guided brew.** It shows your recipes and
  starts none (#860). Android.
- **Flow calibration suggestions wait for the recipe** — a suggestion made by a
  recipe's shot shows once the recipe is done or ended, not between its steps
  (#865). Android and web.
- **A paused recipe run now times out after 20 minutes** — before, a paused
  guided brew stayed open until it was ended by hand. Web and Android.
- **A shot's detail in History has one Save** — every edit on a shot's detail
  (dose, rating, tags, notes, next time, grind and speed, bean, grinder,
  barista and drinker, privacy, and a logged brew's facts) waits until Save,
  which writes it once, settles the bag once and sends it to Visualizer once.
  Save sits in the detail's header next to ⋮, stays in view while you scroll,
  and is greyed out until something changed; "Discard changes" in ⋮ puts
  everything back. A Dose stepper now sits beside Grind under the chart, with
  where the dose came from ("typed (weighed 18.1 g)") under it, and values
  worked out from a pending edit, such as the ratio, show it. Leaving with
  unsaved edits, or a delete, start-from-shot or selection change that would
  drop them, asks "Discard unsaved changes?" (#978, X43). Android and web; new
  on Android, where a machine shot showed no dose.
- **Devices › Scale on Android is one table of scales, and each row is the
  scale** — the dose and brew scales sit side by side on a tablet (stacked on a
  phone), each with its live weight, status, Tare and a cog for its settings.
  One scale gets the full width and large digits. One Connect button opens a
  Scales sheet for either role, and picking a scale happens inside that row
  instead of a separate dialog. On the tablet a scale's settings open in a
  column beside the table; on the phone, in a sheet. Reset peak moved into the
  brew scale's settings; the timer shows only for scales that report one,
  and now stops and resets from the app as well as starting; the
  rail has a Dose dot beside Brew; Recent activity and the top-bar reconnect
  arrows are gone (#988).
- **Devices › Scale is one table of scales, and each row is the scale** — the
  dose and brew scales show side by side (stacked on a phone), each with its
  live weight, status, Tare and a cog for its settings. One scale gets the full
  width and large digits. One Connect button opens a Scales sheet for either
  role. Reset peak moved into the brew scale's settings; the timer shows only
  for scales that report one; the always-empty Recent activity log is gone
  (#988). Web.
- **Recipes are on in the Android app** — it opens the recipe Library and
  runner by default. Android.
- **Android scale changes between recipe steps** — Pair, Choose another and
  Forget are now blocked only during a shot, steam, hot water or a flush, as
  on web; between recipe steps or during descale they work.
- **Devices connect one at a time, once they are seen** — the DE1, the brew
  scale, the dose scale and the grinder no longer connect over each other.
  Each connect waits until the device is heard advertising, then has
  Bluetooth to itself: the DE1 first, then the brew scale, the dose scale
  and the grinder, with the search paused while it connects. A scale that is
  asleep or out of reach no longer holds Bluetooth up for the others; Retry
  now still tries it straight away, for up to 4 seconds. At launch and when
  Crema comes back to the front, a remembered scale that isn't heard within
  about 3 seconds gets the same short try. The dose scale and
  the grinder wait while a shot runs, the search runs at full speed only
  while Crema is on screen, and a dose scale's search no longer gives up
  after 10 seconds. Android.
- **Blind espresso stops near the target** — when the scale can't be trusted
  for the stop (it lost its link, or a disturbance took the weight stop), an
  espresso with a weight target now stops on the water the machine has poured,
  bounded by what this machine's weighed shots kept out of the cup plus a
  margin, instead of running on to the volume backstop. It never stops early:
  without at least 8 recent, consistent weighed shots at a dose within 1.5 g,
  the backstop stays (#753). Android and web.
- **Steam, Hot water and Flush do what they showed when you touched them** —
  a run that ends under your finger on its Stop no longer turns the tap into
  a new start, and Brew's three buttons start nothing for a second after a
  run ends. Stop always goes at once, and Flush now stops a running flush on
  Android too. The group head's buttons are unchanged (owner decision X60).
  Android and web.
- **New recipe on Brew** — the Brew tab's "New recipe" opens the same editor as
  the Library, with every kind of step, and the recipe you save there is picked
  to brew next. Android.
- **One confirm dialog, one set of words** — every confirm (about 31) now
  has the same shape on both shells: a question for a title, a body that
  names the shot (by date and time), bag or device, then Cancel and the
  action. The action is red only when the core marks it dangerous, and no
  confirm has an icon (#602, X44). A typed word appears once, in the field.
  Over an editor, Cancel reads "Keep editing". Choices like "Back up first"
  (Free up space, Replace) and "Also bring back N shots" (Merge) sit inside
  the one dialog. Deleting a roaster with bags offers to keep or delete them
  on web too. Restore counts and other text say "bag", not "bean". Android
  and web.
- **Reset preferences asks through the core** — a new `ResetPreferences`
  confirm action, a plain yes that keeps the library. Android and web.
- Unsaved-change confirmations use the same wording throughout the web and Android editors.
- **DE1 firmware 1358 is now called stable** — Decent published it as stable on
  its firmware release page on 2026-12-09. A DE1 on an older build is offered
  1358. Build 1333, which Decent's own app still installs, is now shown as an
  older build: you can still pick it to go back, and Crema never recommends it.
  Android and web.
- 16 built-in profiles (Londonium, Blooming Espresso, Rao Allongé, Extractamundo Dos! and others) no longer start with a doubled 2-second first step on a Bengle or on DE1 firmware 1337 and newer, as in Decent's own app. On a Bengle the doubled step made the flow dip. On older firmware, which can skip a first step, the DE1 still gets the 2 seconds in front, exactly as before, and Crema shows them as part of the first step.
- For those 16 profiles, the pre-infusion time you set is now the profile's own. On older firmware the 2 seconds come on top of it.
- **Forget asks first and disconnects, on both shells** — Android's Forget
  for the DE1 or scale now asks, in the same words as web, then disconnects
  the device as well as forgetting it; a DE1 that is pouring asks the
  usual "disconnect while pouring" question too (#618).
- **One message and one way out when "Require scale to start" refuses a
  shot** — both shells say the same thing and either reconnect the
  remembered scale or offer Connect (on Android, from the status card)
  (#637).
- **History exports match on web and Android** — Export writes Crema's own
  file (`.crema.jsonl`) of every shot or of the current filter on both
  shells, with Community v2 (`.jsonl`) as a second choice (#625). One shot's
  download is a Community v2 `.shot.json` file on web, Android phone and
  Android tablet alike; the tablet no longer opens the share sheet.
- **History filters match on web and Android** — Android's tag filter takes
  several tags at once (a shot must carry them all), as web's does (#627).
  Both shells show the six most used profiles as pills and the rest under
  "More…" (#643), and web sorts by Yield and Time too (#641). Opening one
  shot from Brew's last-shot card keeps your filters on both shells, and the
  list says "Hidden by your filters · Clear" when they hide it (#629).
- **Keep screen awake** replaces "Screen off after" in Settings › Display
  (X41, #961): *Until the screensaver starts*, *For 5, 10 or 30 min* (or any
  time), *Always* or *No, use device setting*. Crema only keeps the screen
  on; the device turns it off. A screensaver you set always shows before the
  screen goes dark, and the hint says what happens after Crema lets go.
  Tablets default to *Until the screensaver starts*; phones to *No, use device
  setting* with no screensaver. Web offers the same choices except the
  screensaver one, while the tab is open.
- **The no-scale stop never stops early** — it now ends the
  shot on the water the machine has poured, past what the puck can hold:
  Decenza's 0.95 × dose + 15 g by default, or this machine's weighed shots
  plus a margin once there are enough of them, and never before the estimate
  reads the target (#778). Shots without a scale may run a few grams long;
  the live estimate on screen can read the target a moment before the stop.
  Android and web.
- **One "Sleep after" for every wake** — the idle Sleep after setting now
  sleeps the DE1 however it woke: from Crema, its own button or a scheduled
  wake (#931). Scheduled wakes no longer have their own "sleep after use" and
  "at most" times, and "Sleep after the last shot" is gone: a shot counts as
  use. Sleep times stay. A Bengle still stays awake for its wake window.
  de1app's awake window is imported as the Bengle's window only. Android and
  web.
- **A scale glitch early in the shot ends it late, never early** — if the
  scale stalls, jumps, connects or drops out before coffee reaches the cup,
  stop-on-weight is off for that shot and it stops on the water the machine
  poured (past the target by a few grams, once you have about 8 weighed
  shots) or on the volume backstop. A cup that was never tared and never
  settles now gets the backstop too, instead of running to the profile's end
  (#753). Android and web.
- **A cup or spoon set down during preheat is tared, not guessed** — with
  auto-tare on, something set down on the scale before the pour is now zeroed
  by a real tare once the reading holds still, as Decenza does, instead of
  Crema estimating its weight. If it can't be tared in time, or is lifted
  off below the zero, the shot stops by water volume instead of by weight.
  With auto-tare off nothing changes. A tare the scale doesn't confirm
  before the pour keeps the weight stop off until it does.
- **One "Hide from library" for built-in profiles** — it now has the same
  name on every layout, hides at once without a confirm (hiding loses
  nothing), and offers Undo; it is no longer styled as a delete (#632).
- **"Export all profiles" writes what the library shows** — built-ins first,
  hidden ones left out, then your own profiles, on web and Android alike
  (#634). On Android a single profile's Download now saves a `<name>.json`
  file instead of opening the share sheet.
- The “This cup” chip on Brew, with Reset and Save, now also shows on a recipe
  with a shot, such as a flat white. Hand brews still don't show it. Android.
- Profiles, beans and recipes are all called favorites now, everywhere:
  "Add to favorites" and "Remove from favorites" replace Pin, Unpin and
  Favourite.
- On Android, favorite recipes come first in the Library and in Brew's picker,
  then the ones you made last, as on the web.
- Updated the local history compatibility version so older builds cannot read or write history with an incomplete view of active recipe groups. Update all open web tabs together.
- **Recipe Shot step: choose a profile** — on Android too, the step's Profile
  opens the chooser in the step sheet: search, the Library's chips with
  counts, Used lately then A to Z with each profile's curve, the step's
  profile ticked, and on a tablet a preview with Use this profile. A
  read-only recipe's Profile no longer opens a picker. Web's preview now
  shows the profile's own pre-infusion seconds.
- **Recipe Shot step: choose a profile** — the step's Profile opens a chooser
  in the step sheet: search, the Library's chips with counts, Used lately then
  A to Z with each profile's curve, the step's profile ticked, and on a wide
  screen a preview with Use this profile. Web.
- **A recipe's shot changes in Quick Controls** — on a recipe that pulls one
  shot, Brew shows the dose and yield as one line, "18 g → 36 g · 1:2", instead
  of a stepper. Tap it, the Shot row or the Quick Controls button to change the
  dose, yield, brew temperature and pre-infusion for this cup, with Keep, Scale
  and Back under the dose. The button is there for every such recipe, not only
  one with steam to come. Web and Android (#1494).
- **Wake on recipes** — while the DE1 sleeps, a recipe that uses the machine
  shows Wake in place of Start, as a profile does. A tap only wakes the DE1.
  A recipe made by hand keeps Start. Android and web.
- **Scales too slow to stop on weight are refused** — a cup scale that
  reports less often than about twice a second can't stop a shot on time, so
  Crema no longer stops on its weight: the shot shows "This scale reports too
  slowly for stop-on-weight" and ends on its volume limit or the profile's
  own end instead, late but never early. The refusal lasts the shot, even
  if the scale speeds up again, unless it read only zero while slow and
  its first reading back fits the coffee poured meanwhile (as after a
  Bookoo's tare). Hot water by weight keeps your
  volume. A scale that was already trusted when it slowed down keeps the
  flow estimate (X13). Android and web.
- **A paired remote edits the hub's cup like the hub does**: a ratio is sent as
  a ratio (not converted to grams on the remote), and the remote shows the
  hub's next cup with where each value comes from. Hub and remote must run
  the same version: the relay's cup commands changed (#663). Android.
- **Save on Brew writes to the recipe you're making** — with a recipe armed,
  the dose, yield, temperature, pre-infusion and steam milk or time you
  changed for this cup are saved to the recipe, with Undo, and the next cup
  uses them. A recipe with one shot never saves to the profile (#1494); for one
  with more, "Save to profile instead…" still does (#1390).
- **Scheduled wake windows hold off the idle sleep** — while a scheduled
  wake keeps the machine awake, Crema's idle sleep waits for the window to
  end, as de1app does, and editing the schedule (another day, say) no
  longer cuts today's window short (#678).
- **Your Bengle's wake-time limit is shown** — when a schedule makes more
  wake times than a Bengle can hold (32), the editor says how many won't
  wake it; the first 32 are still sent (#678).
- **"Smooth pressure curve" works on Android, the same as on web** — the live
  chart's pressure smoothing (a rolling mean over five samples) now comes
  from one place, is saved, and travels in backups between web and Android.
  A choice made on web before this update is kept (#630, X8).
- **Recipe step sheet on a phone** — a full-width bottom sheet, as on web,
  in place of a centred card; a tap above it closes it. Android.
- **The weight row says what happens when the scale drops out** — when the
  scale stops reporting or is disturbed before the cup has weight, the note
  now reads "Crema will stop by water volume" instead of asking you to stop
  the shot by hand: since the late-only water bound, the shot ends on its
  own.
- **"Stop on estimated weight without a scale" states its limits** — until
  enough shots are weighed with a scale it stops a little late to be safe,
  and a dose entered lower than the real one can still stop early. Web and
  Android now show the same words.
- **Recipes are on in the web app**: on a browser whose history has moved to
  the new store, it opens the recipe Library and runner. Web.
- **Accessories wait while a shot runs** — in the browser, a dose scale,
  grinder or thermometer that lost its connection reconnects after the shot
  instead of during it, for at most 3 minutes, as on Android. The DE1 and the
  cup scale still reconnect at once.
- **Clearer webhook prompt after a restore** — on web, the prompt now names
  only what the backup would change, as on Android: a new address with its
  host, the switch turning on or off, and which events would send (#896). A
  webhook URL saved with a non-English host name is rewritten to its `xn--`
  form, so it keeps sending. Android offers the webhook from a web backup
  made before webhooks were shared, and asks first, like web.
- **A paired phone can't start the machine behind a running recipe** — while
  a recipe is running or paused on the Crema that runs the DE1, that Crema
  turns down Coffee, Steam and Hot water from a paired phone or tablet and
  says "Start it from the recipe": the recipe's own Start names its step. Any
  of the three that reaches it more than 3 s after it was tapped is turned
  down too ("That tap came too late"). Stop, Sleep, Flush, Steam rinse,
  Descale, Clean, Tare and everything on the DE1's own Crema work as before,
  and so do starts while a recipe is only armed. Update Crema on every device
  you pair. Android.
- **A recipe's Start goes at once on the web** — Start on a recipe's coffee,
  steam or hot-water step no longer waits while Crema saves a shot to History.
  It's still refused while a recipe shot is waiting to be saved, since that
  shot couldn't be kept. Web.
- **Recipe taps act at once, and History catches up** — on Android, Start,
  Next, Skip, Back, Mark done, a pick or tap from a paired phone, and the scale
  readings and timer of a hand step no longer wait for the last shot to be
  saved: the recipe moves on straight away, and each change is saved behind
  it, in order. If saves keep failing, the recipe you're on keeps going, and
  a new recipe, and Start on a coffee, steam or hot-water step, are turned
  down with how many changes are waiting ("2 waiting to be saved") until they
  are saved. "Not part of this recipe" and Undo of a discarded shot are still
  turned down while something is being saved ("Still saving what just
  finished"). Android.
- **Recipe taps act at once, and History catches up** — on the web, Start,
  Next, Skip, Back, Mark done, and the scale readings and timer of a hand step
  no longer wait for the last shot to be saved: the recipe moves on straight
  away, and each change is saved behind it, in order. If saves keep failing,
  the recipe you're on keeps going, and a new recipe, and Start on a coffee,
  steam or hot-water step, are turned down with how many changes are waiting
  ("2 waiting to be saved") until they are saved. "Not part of this recipe" and
  Undo of a discarded shot are still turned down while something is being saved
  ("Still saving what just finished"), and a restore or an update's reload waits
  for it. Web.
- **A bag's weight is saved together with each shot** — a shot and the coffee
  it took now land in one write, so closing Crema at a bad moment or a full
  phone can't take a dose twice or lose one. A shot still waiting to be saved
  comes off its bag when it lands: until then you can't type that bag's
  weight or make a backup, and Crema says why (#1342). Android.
- **A bag's weight and its shots are saved together** — the coffee a shot or
  brew uses now comes off its bag in the same save as the shot, so closing or
  reloading the page at the wrong moment can't leave a shot saved without its
  dose taken, or take it twice. While a shot is still being saved, or History
  can't be opened, a bag's Remaining and size can't be changed: the rest of
  the bag is saved, and Crema says why. An import then leaves a bag you
  already have as it is and names it, and a restore doesn't start. Web.

### Removed

- **Shot history no longer follows a second open tab** — it runs in one tab
  now, so shots saved, moved or recovered in another one don't appear until you
  reload. If a missing history turns out to be there again, Crema leaves it as
  it is and asks you to reload. A browser without Web Locks can still open two:
  use one tab there, or the last one to save your shots and settings wins. Web.
- **Crema no longer passes changes between open tabs** — it runs in one tab
  now, so your beans, recipes, profiles, settings and counters are no longer
  picked up from a second one. A browser without Web Locks can still open two:
  use one tab there, or the last one to save wins. Web.
- **A restore or a factory reset no longer pauses other Crema tabs** — Crema
  runs in one tab, so there are none to pause. The "A restore is running in
  another tab" screen is gone. A shot an older version kept aside during a
  restore is still added to your history at the next start. Web.
- **The old guided brew is gone**: recipes have one runner. Where recipes can't
  run, Brew still shows the recipe and its steps, with Start off and a line
  that says why. Web.
- **Web: placeholder Screensaver row and "Save as profile"** — Settings ›
  Display no longer shows a Screensaver switch that nothing read, and a
  shot's menu no longer offers "Save as profile", which only showed a
  "coming later" toast (#616, #642). The stored screensaver setting is kept.
- **The "Add 0.5 g" dose nudge on the phone's Scale screen**: set the dose
  in Quick Controls. Android.
- **"Telemetry rate"** — the setting is gone from both shells: web's chart
  now draws every sample, as Android's always has, and Android's row never
  did anything (#630, X8).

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
- **A DE1 that won't sleep doesn't keep Crema running** — when Crema woke
  your DE1 in the background and its idle sleep doesn't take, Crema stops
  waiting for it 15 minutes after the sleep time and tells you the DE1 is
  still awake, instead of extending the wait each time (#1015). Android.
- **A shot's curve isn't marked unreadable while it's being saved** —
  opening a shot just as a missing curve was filled in could mark the new
  curve unknown, and a later Visualizer download could then replace it
  (#1015). Android.
- **Pairing a second device no longer hangs when you type the code at once** —
  a code entered just as the other device's first message arrived could be
  lost, and you had to start the pairing again (#1015). Android.
- **Crema no longer forgets your DE1 or scales after an early settings
  change** — a setting saved in the first moments after launch could store
  them as not paired, so if Crema was closed right after, the next launch
  didn't reconnect (#1015). Android.
- **A tab no longer saves over data it can't read** — when another tab had
  saved something this tab couldn't read, this tab's next save replaced it
  for good. The unreadable data is now kept aside first. While there's no room
  to keep it, or a different copy is already kept, the save waits and the
  banner says so (#1015). Web.
- **Stop-at-weight learning and flow calibration save again without a
  reload** — once damaged data that a full browser storage had kept in place
  could be set aside, saves stayed off until the page was reloaded (#1015).
  Web.
- **A bean archive with too many entries says files and folders** — the limit
  counts both, but the message only said files (#1015). Android and web.
- **A backup no longer splits a shot from its bag's balance** — a shot that
  finished just as a backup began could go into the backup with its dose
  taken off the bag while the bag kept its balance from before the shot, so
  a restore counted the dose wrong. The backup now starts again when that
  happens, and says to try again if the bags keep changing (#1015). Web.
- **Opening Crema just as a background wake ends no longer leaves it dead** —
  the wake's ending could close the session under the open screen, so the app
  stopped responding until a restart (#1015). Android.
- **A dose weighed during a shot is kept for the next one** — when you had
  typed a dose over your last weigh and then weighed the same dose again
  while the shot ran, Crema took the new weigh for noise. The kept shot then
  used up the old weigh, so the next shot ran on the profile's dose. A weigh
  made during a shot is now always held for the next shot (#1019). Android
  and web.
- **Background wake and sleep follow-ups** — a Bengle that woke itself for
  its scheduled window while Crema was away is now put back to sleep 2 h
  after the window, even with "Sleep after" set to Never, as when Crema sees
  the wake happen. On Android, a background window whose safety alarm fired
  early sets that alarm again. A window started just as the previous one
  ended no longer has its connection closed under it (#1029).
- **A scheduled wake survives a dropped connection** — if the Bluetooth
  connection to the DE1 dropped just after it was made and before the wake
  was sent, the wake was lost for that day. It now goes out when the same DE1
  is connected again, up to 10 minutes after its time. On Android, tapping
  Keep awake just as "Sleep after" puts the DE1 to sleep now wakes it again
  instead of ending the background connection (#1029).
- **A deleted shot stays deleted when its record can't be saved** — if
  Crema couldn't save its list of deleted shots, a shot you deleted was
  still removed, and a Merge from an older backup could bring it back
  after a restart. The shot now stays, and Crema says the delete didn't
  go through (#1034). Android.
- **Editing a recipe shot from its edit sheet saves** — the rating, notes,
  tags and other annotations of a shot a recipe recorded now save from the
  shot's edit sheet. Its bag, dose and other recorded facts can't be
  changed there, and Crema says so instead of dropping the edit (#1034).
  Android.
- **A damaged deleted-shots list keeps Merge refused after a reload** — when
  part of the list of deleted shots couldn't be read, Merge from a backup
  was refused only until the page reloaded. After a reload a Merge could
  bring back a shot you had deleted. It now stays refused until Erase all
  data (#1034). Web.
- **A full phone no longer locks Free up space** — when a recipe shot was
  waiting to be saved with too little room left for it, Free up space and
  shot deletes waited for it, so nothing in Crema could free the room.
  Crema now keeps a little space back for that shot, saves it, and then
  lets you free up space (#1059). Android.
- **A second tab no longer saves another tab's recipe shot** — with recipes
  on, a tab whose saved history marker was missing could save the shots
  another open tab was still saving, and hold that tab's saves back. It
  now checks which tab runs recipes first, and shows that Crema is open in
  another tab (#1059). Web.
- **A recipe refused while the DE1 is busy says why** — arming a recipe, or
  a step's Next or Skip, while a flow runs now names it ("Finish steaming
  first") instead of "Finish what the DE1 is doing first". A firmware
  update blocked by a running recipe now says "Finish the recipe first".
  Android; the firmware line on web too.
- **Recipes with a shot or water step, and teas, brew on Android** — Brew's
  picker lists them, their Library card has Make it now, and the runner
  brews them. Every recipe card now has the same shape: its method and
  numbers where it has a hand brew (else its steps), Make it now, and ⋯ for
  Edit, Duplicate, Make default and Delete or Hide. The phone Library's New
  profile button shows only on Profiles, so it no longer covers a recipe
  card's title. Android.
- **The DE1 connects without a scale or grinder in its way** — while Crema
  waited in the background for a scale or grinder that was away, that search
  could run at the same moment as the DE1's own connect and slow it down or
  make it fail (#1067). Android.
- **A hand on the cup as the shot starts no longer stops it at half yield** —
  on a scale that sends its readings in bursts, a few grams held still on the
  cup in the first second of flow could convince Crema that coffee had
  reached the cup. When the hand lifted, Crema stopped the shot on an
  estimate counted from that weight, around half the target. Crema now waits
  for the cup to really gain weight before it trusts the scale, so a still
  hand ends the shot by volume, late rather than early (#1080). Android and
  web.
- **A shot finished on a nearly full phone is no longer lost to a badly
  timed refill of the space reserve** — Crema keeps a few MB aside so a shot
  can still be saved when the phone's storage is full. If storage filled up
  while Crema was writing that reserve back, a shot finishing at that moment
  could release the reserve before its space was free again, fail to be
  stored, and be lost when the app closed, along with its bag's weight. The
  shot now waits for the reserve's write to finish, so the space it frees is
  there (#1086). Android.
- **Notes typed on a phone set up as a remote are saved** — Saving notes
  or a rating on a shot the phone recorded before it became a remote did
  nothing and cleared what was typed. They are saved now (#1086). Android.
- **Wake machine with screensaver says what it does** — the setting's note on
  Android still described the behaviour from before #1077. It now reads as on
  the web: a tap on the screensaver wakes the DE1 only when Crema's idle timer
  put it to sleep; a sleep chosen at the machine, with the power button or by
  the schedule stays. Android's screensaver now runs on the core's rules, the
  same ones the web uses (#1088). Android.
- **Steam time from milk, in odd moments** — a steam time from the milk jug
  that the DE1 couldn't take is not set later once the jug is gone; milk
  that ends eco mode just as steam starts still brings the steam heat back;
  a DE1 whose serial can't be read keeps its calibration through a short
  drop; a stop that ends before the serial is read is not lost; and a
  calibration file with an entry this build can't read keeps the rest
  (#1095). On Android, settings meant for one DE1 never reach the next one
  after a switch, and a steam time waits its turn behind a slow read.
- **Hot water always pours your dose and steam keeps your time after a lost
  reply** — when the DE1 never confirmed a new steam time, hot water started
  during that steam could put the old time back, or pour the old dose until
  it was next idle (#1095).
- **No steam-time change on a steam started right after waking** — when
  Crema couldn't read the DE1's steam settings on connecting to it asleep, its
  own could arrive just as you started steam. They now wait until the DE1 is
  idle (#1095).
- **Connecting another DE1 starts afresh** — with the first one's link lost
  during a shot, steam or hot water, the next DE1 was taken for the same one:
  two steams could be recorded as one, and a stop meant for the first could
  reach the second (#1095).
- **A new steam time sticks** — a steam time you set just before steaming in
  eco mode is no longer undone when the steam heater comes back up; after the
  DE1 reconnects without leaving Idle, a new steam time reaches it right away
  instead of after the next steam; and a steam time you type is kept as yours
  (#1095). Hot water pours the dose you just set even while a steam time is
  on its way to the DE1, and a steam time whose write timed out is sent
  again once the DE1 is idle. Android and web.
- Web: in the bag editor, a grinder's Preset, Grind rpm and Feed rpm now sit
  inside that grinder's box.
- **A search for another grinder now ends after 10 seconds** — if the
  connected grinder dropped during the search, Crema kept searching and could
  switch to another grinder much later (#1100). Android.
- Undo after a bag's grinder settings puts the old speeds back too when the
  grinder drops off right after changing its preset.
- Saving a grind while the grinder's presets can't be read no longer stores a
  preset that can't be found again, which stopped the bag's speeds from being
  sent too. If the bag has a preset or manual mode saved, its grinder settings
  stay as they were and only the grind is saved. Otherwise the speeds are saved.
- Saving a bag in the editor keeps a grinder speed that was changed elsewhere
  while the editor was open.
- **A short scale stall near the end of a shot no longer stops it early** —
  when a scale went quiet for a second or more and then sent the readings it
  had queued all at once, Crema could read them as a burst of flow and stop
  the shot about 6 g early. Android and web. (#1111)
- **A remote no longer swaps your saved DE1 for its hub's** — using a device
  as a remote used to replace the DE1 it remembers with the hub's, so back on
  its own it went looking for the wrong machine. It now keeps its own (#1116).
  Android.
- **Tare no longer zeroes the scale while hot water pours** — it reset the
  weight the pour was measured by, so the DE1 could pour more than you asked
  for. Crema now says hot water is pouring, as it does during a shot, and the
  automatic tare at the pour's start is unchanged (#1120). Android and web.
- **A backup can be restored straight after "Erase all data"** — it was
  refused until Crema was restarted. A history that can't be read still
  refuses a restore (#1127). Android.
- Android: milk on the scale no longer counts as coffee on the tablet's Brew.
  Between shots, a container holding milk reads as an empty scale in Yield and
  Ratio. The weight tile still shows the milk.
- Web: milk on the scale no longer counts as coffee on Brew. Between shots, a
  container holding milk reads as an empty scale in Stop conditions and Ratio.
  The weight tile still shows the milk.
- **The phone's "Est. time" no longer adds up step limits** — Adaptive Allongé
  showed 38 minutes. The time now allows for the yield and each step's volume
  limit, and shows "—" when the profile's steps don't say how long the shot
  takes (#1132). Android and web.
- Web: Brew's reading tiles no longer cut off their second value on screens
  about 1240 to 1630 px wide. They sit two by two there.
- Web: in Quick Controls, the Steam heading no longer runs into Hot water on
  narrower tablets.
- Web: Brew's Coffee button no longer runs off the right edge on screens about
  1200 to 1360 px wide.
- Web: Quick Controls' steppers no longer run over each other on tablets about
  1025 to 1300 px wide.
- Web: in Manual, the step card shows the whole step on screens from about
  1180 px wide.
- **A setting changed right after connecting stays changed** — a steam,
  hot-water or flush setting you changed while Crema was still sending its
  settings to the DE1 could be overwritten by the older value, while the app
  showed the new one (#1143). Android.
- **Safe mode's "Reset device" forgets the dose scale too** — it still
  connected at the next launch (#1146). Android.
- **Erase all data forgets your paired devices too** — the DE1, both scales
  and the grinder stayed paired after an erase; now they are disconnected and
  forgotten, as in the web app, and the question before an erase says so on
  both (#1152). Nothing is erased while the DE1 you're connected to is
  running or a firmware update is under way: Crema says so instead. Android.
- **A scale that catches up no longer stops a shot early** — when a scale
  goes quiet for a moment and then sends the readings it held back all at
  once, stop at weight reads them at the scale's own pace instead of as a
  burst of flow, so the shot stops at its target (#1166).
- **A hand brew's pours add up to its water** — when a recipe's water is a
  ratio and the beans weigh more or less than the recipe's, the last pour now
  ends exactly at the water shown (it could be 1 g off), pours written as
  "+50 g" follow the dose too, and ice on the scale doesn't (#1215). Android
  and web.
- **The dose scale weighs beans for bigger hand brews** — while a recipe
  that takes more than 24 g is picked, a weight over 30 g counts as its beans
  when it is within 25% of the recipe's dose. Only the hand brew uses it: the
  espresso dose stays as it was (#1216).
- **On web, a pick between a recipe's steps ends it, with Undo** — picking a
  recipe or a profile in Brew while a recipe waited between its steps left it
  running, and a library load or a bag there could fail to end it on a shot
  step. Now the recipe ends, the pick is made, and Undo puts the selection
  back, as on Android. A recipe armed to start on the first pour is left
  instead, and the pour no longer starts it (#1226). Web.
- **History's rows fit a small tablet** — on a tablet about 1024 dp wide, or
  with larger text, each row in History goes on two lines, as on the web:
  the time and name first, then the curve or mark, the stars and the
  figures. Names such as a recipe's no longer shrink to one letter (#1238).
  Android.
- **A setting change can't be undone by an older one** — when Crema was
  busy, a steam, hot-water or other machine setting you had just changed
  could reach the DE1 before an older one, which was then left in place
  (#1256). Android.
- **Replace restores a history with recipe shots** — on Android, once a
  shot had been pulled on the recipe boot, a Replace stopped half way and
  said storage might be full, after bags, recipes and profiles were already
  replaced. It now restores those shots as the backup has them, notes
  included. A shot that really can't be restored stops the restore before it
  changes anything, and says why (#1262). Android.
- **Merge keeps a run's own row** — when a Merge brought a newer copy of a
  recipe run, the run's own row here could be removed without the backup's
  copy taking its place. Now the backup's copy comes back (#1262). Android.
- **A backup no longer says there's nothing to back up when there is** — a
  device whose only data was its maintenance log, Visualizer settings, flow
  calibration or deleted-shots list had "nothing to back up". It now backs
  it up, and a new install still has nothing to back up (#1273). Web.
- **Erase all data erases the scheduled wake and crash reports** — it now
  cancels the scheduled wake and its sleep backstop and deletes what they
  kept about the last espresso machine, and deletes saved crash reports
  (#1273). Android.
- **A backup no longer says there's nothing to back up when there is** — a
  device whose only data is its maintenance log, Visualizer settings, flow
  calibration or deleted-shots list now backs it up, as web does (#1273).
  Android.
- **A restore checks the flow calibration first** — a restore now refuses
  when the flow calibration couldn't be read, as web does (#1273). Android.
- **Erase all data says what it couldn't delete** — when a saved file can't
  be deleted, Erase all data now says so for every kind of data, not only
  shots and bags, and a restore leaves that data alone until the file is
  gone instead of writing over it (#1273). Android.
- **A backup of only deleted bags or containers goes out** — a device whose
  only data is a deleted bag, roaster or container backs it up, as web does,
  instead of saying there's nothing to back up (#1273). Android.
- **Wake only wakes.** A Wake that arrives late, from a button, the screensaver, the scale or a paired device, no longer stops a shot, steam or water that has begun meanwhile. A paired device needs this version of Crema too, or its Wake is refused.
- **Crema says when a Wake didn't work.** If the DE1 hasn't woken a minute after you tapped Wake, Crema tells you, so you can try again.
- **An armed recipe keeps its profile when you pick another bag** — a bag
  linked to a different profile, picked here or on a paired phone, loaded that
  profile and ended the recipe without a word. The recipe now stays ready with
  the new bag and its grind, and a message says the bag's profile wasn't
  loaded (#1307). Android.
- **An armed recipe keeps its profile when you pick another bag** — a bag
  linked to a different profile loaded that profile and ended the recipe
  without a word. The recipe now stays ready with the new bag and its grind,
  and a message says the bag's profile wasn't loaded. A bag made with Quick
  add is now picked like any other: while something is being made it's added,
  but not made active (#1307). Web.
- **Replace brings back a shot you just deleted** — on Android, a Replace
  restore started while a delete was still being saved could leave that shot
  out, though the backup had it. The restore now waits for the delete first
  (#1313).
- **A note or rating changed while a recipe is still saving is kept** — on
  the web, such a change to a saved shot stayed on screen, but could be lost
  if the page was reloaded before the next save. It now waits its turn and is
  saved after the recipe, even if saves are failing and the page is reloaded
  in between (#1315). Web.
- **A brew you log by hand is kept if the page closes right after Save** — a
  reload at that moment could lose the brew. It now comes back at the next
  start, and its dose is taken from the bag once. Web.
- **A recipe in progress survives the history update** — when Crema closes
  during a recipe and the next start moves your shot history to its new
  format, the recipe now goes on where it was (#1333). Android.
- **An edit made while Crema's storage restarts keeps the rest of the shot** —
  a restore or another change saved just before the restart is no longer
  overwritten by the next edit of the same shot. Web.
- A recipe shot still waiting to be saved when the history is lost is kept in the recovered history, as an ordinary shot. Web.
- **A lost shot history can be recovered when Crema doesn't start** — Start
  empty and Restore a backup did nothing on the screen that says Crema could
  not start. They now ask first, and Crema starts again once you have chosen
  (#1343). Web.
- Recipes come back by themselves: when the shot history couldn't be opened at the start and opens later, Crema reloads once if nobody has touched the page yet and no device is connected. Otherwise it shows "Recipes are ready" with a Reload button. Web.
- Recipes work on the very first visit: Crema sets itself up and reloads once before it shows. On a slow connection it starts without them, and they follow a little later. Web.
- When the browser's storage doesn't answer, "Try again" looks for the shot history again instead of waiting for the first try. Web.
- **Crema starts even when your shot history can't be opened** — espresso, steam, water, the scale and profiles work. New shots are kept aside and show in History, and only recipes, past shots and bag weights wait (#1343). Web.
- **Crema opens your shot history again by itself** — it tries after 15 seconds, after 30 seconds, then every minute, and when you come back to it. Reload Crema once it is open to run recipes (#1343). Web.
- Brew and the Library say why recipes can't run. The old timed pour-over guide no longer starts in their place. Web.
- A lost shot history can also be recovered from the old copy, when there is one. Web.
- A shot you deleted while the history was closed stays deleted when it opens. Web.
- **A shot made before your history has opened keeps its curve** — if you
  closed Crema before it could save the shot, the shot came back without its
  curve. An edit made in that time could be lost too (#1343). Web.
- A history you recovered stays the one Crema opens, even when the browser couldn't save which one that is. Web.
- **One device publishes a DE1 over MQTT** — two devices with MQTT on no
  longer overwrite each other in Home Assistant. The one connected to the DE1
  publishes; the other says "Another Crema publishes this DE1" and starts
  again once it is connected to the DE1 (#1351). Android.
- **One device publishes a DE1 over MQTT** — two devices with MQTT on no
  longer overwrite each other in Home Assistant. The one connected to the DE1
  publishes; the other says "Another Crema publishes this DE1" and starts
  again once it is connected to the DE1 (#1351). Web.
- A shot pulled after Crema's engine restarted on an internal error, and an aborted shot kept with Undo, are now stored safely before they are saved to the history, so closing the page no longer loses them. Web.
- A shot pulled after such a restart keeps its bag, profile, grinder and grind, and its coffee comes out of the bag. Before, the bag didn't go down. Web.
- When this browser can't store a shot, a notice says so until it is saved, and closing the page asks first. Tapping Reload meanwhile says that Crema is still saving, instead of that the machine is busy. Web.
- **A lost shot history can be recovered while a recipe shot waits** — every
  recovery choice was refused as long as a finished recipe shot was waiting to
  be saved. Now the shot goes into the new history as an ordinary one and
  counts against its bag once, and recipes run again without a restart (#1373).
  Android.
- "Restore a backup" on the lost-history screen works without a reload. Before, the restore failed, and so did any backup after a recovery, until Crema was reloaded. Web.
- **The screensaver stays off a recipe in progress** — the DE1 falling asleep
  no longer brings it up over the steps, and it goes when a recipe starts under
  it, on the first pour or on the main device. After 20 minutes with no
  progress the recipe ends as before, and the screensaver may show (#1400).
- **This cup's values reach a recipe's shot** — values set before Start were
  dropped when the recipe was armed, and its card showed the recipe's own dose.
  Once Start is accepted the shot keeps what it started with: a change, a reset
  or a remote is refused, and says so. A profile's yield can still change
  while its shot runs (#1490).
- **Done's "Back to … · Save" stays while the card does** — the line and its
  Save stopped a minute after the cup, with the card still on screen. They now
  stay until the next cup starts, you pick another recipe or profile, or you
  save (#1494).
- **A steam time set before Start shows as set, whatever it is** — with a recipe
  picked and not started, seconds that happened to equal the recipe's own steam
  time showed the milk's reckoned time and left Reset off. The Steam step's row
  and sheet now show what Start will use, milk already on the scale included.
  Web.
- **Milk or a steam time set before Start holds with milk already on the
  scale** — Start took that milk as a new weigh and steamed for it instead.
  Now only milk weighed after you set the step changes its time, as once the
  recipe has started. Android and web.
- **Save writes milk you set before Start** — with a recipe on Brew that you
  haven't started, Save left the milk or steam time out: it wrote the dose
  alone, or was off. It now writes both, and Undo brings both back (#1494).
- **The phone's flush time is kept** — in Quick Controls it showed 4 s, and a
  change was never saved or sent to the DE1. It is now the same setting as the
  tablet's (#601). Android.
- **Text fields have names for screen readers** — the search fields, the
  shot's, bag's and roaster's fields and the profile editor's names, notes and
  author (#601). Android.
- **Quick Controls open for a recipe that steams** — while an armed recipe has a Steam step to come, Quick Controls are back beside "Edit recipe" (on a phone, in the top bar), so its milk or steam time can be set for this cup and saved. Web.
- **The yield dot says how long it lasts** — its label in Quick Controls said "for this shot", but the yield target stays off until you pick another profile. Web.
- Web: the profile editor no longer asks to discard changes when an edit was put back to what it was; it compares values, as the other editors and Android do.
- **Brew's dose follows the beans as you pour them** — on web, the live weight
  from the dose scale stayed at what it read when its state last changed
  ("weighing…", "paused"), on Brew's weight tile and under the Dose stepper.
  It now moves with every reading, less the container on the scale. Web.
- **A paired phone or tablet shows the hub's dose scale weight** in Devices, on
  Brew and on a recipe step that weighs there, live. It read "—", or the
  weight from when the scale last settled (#677).
- **Picking the same container again keeps the weight stop** — with auto-tare
  off, picking the container already on the scale once more just before a shot
  could turn stop-on-weight off for it (#677).
- **A Replace restore and a backup no longer run over each other** — a Replace
  waits while a backup is still being built, and a backup started during a
  restore says so and writes nothing. "Back up first" no longer opens the save
  picker after its report was closed, and says when the picker can't open
  (#680). Android.
- **A shot started with a scale button no longer changes the next ones** —
  the yield and temperature you set for one cup now end with that cup, as they
  do when you tap Coffee. They used to stay on for the shots after it, while
  Brew showed the profile's own values. **Require scale to start** now goes by
  the yield you set for this cup, from Coffee as well as the button: it asks
  for the scale when only this cup has a yield, and doesn't when you set the
  yield to 0 (#700). Android, web.
- **Scale buttons after a downgrade or restore** — a button action this version
  doesn't know now does nothing, instead of clearing every button's setting
  (#700). Android, web.
- **Replaying a capture leaves the scale alone** — a scale button press in a
  replayed capture no longer tares the connected scale or shows its message
  (#700). Web.
- **Deleting shots in two tabs at once no longer forgets one of them** — each
  deleted shot is now noted on its own, so a re-import can't bring back a shot
  deleted in another tab at the same moment (#729). Web.
- **Dose on a shot without one** — the Dose stepper is empty instead of
  showing 18.0 g (#767). Android.
- **Android keeps a shot's TDS and extraction yield** — a de1app `.shot`, a
  v2 shot file or a Crema history export brought them in, but Android dropped
  them. It now keeps them, and sends them to Visualizer and Decent and in its
  exports and backups, as web does (#767).
- **Barista on Visualizer** — a shot's first upload carries its barista, not
  only a later edit (#767). Web.
- **Dose on a shot without one** — the empty Dose stepper keeps its height
  on a wide screen (#767). Web.
- **A profile no longer goes to a DE1 that is still waking up** — a profile
  picked just after tapping Wake, or sent as Crema connects and wakes the
  DE1, now goes out once the DE1 reports it is awake, or after 10 seconds if
  it doesn't wake. A shot started meanwhile waits for its profile (#768).
- **Leaving Crema no longer puts the DE1 to sleep unless you quit** — when
  Android closed Crema's screen in the background (to free memory, or with
  "Don't keep activities" on), Crema treated it as a quit and slept an idle
  DE1. Now only swiping Crema away from recents counts as quitting; the
  session keeps running otherwise. Android.
- **The crash-recovery screen no longer reconnects behind your back** — after
  a crash, Crema shows a recovery screen so a saved device that keeps
  crashing it can be reset. Crema still loaded its settings and started
  connecting while that screen was up, so "Reset device" came too late to
  stop the connect. Now nothing starts until you leave the screen. Android.
- **Keep connected while charging uses less battery** — Crema now keeps the
  tablet's processor awake only while the DE1 is awake (until shortly after
  its sleep time) or reconnecting, instead of all day (#822). Android.
- **Another MQTT broker starts fresh on the web** — A kept broker password is no
  longer sent to a different address: type it again, or make a new one.
  "Allow commands from your hub" goes off when you connect to another broker or
  stop signing in. Web.
- **Stop a shot from a recipe's page** — while a recipe is open on Brew and the
  DE1 runs a flow, the button at the bottom is now Stop, or Purge while the steam
  wand puffs. It said Start or End, and neither could stop the flow (#848).
  Android.
- **Calibrate steam** takes the milk from the scale with "Steam from milk weight" off too. No steam time is set from it. (#848)
- **Old steam settings no longer come back** — when sending the steam and
  hot-water settings to the DE1 failed once, Crema's second try could arrive
  after newer settings and replace them, while the app showed the newer ones.
  It's now dropped if newer settings have gone out (#848). Android.
- **Connecting during steam keeps its timer.** If the DE1's settings can't be
  read while connecting, Crema no longer changes the timer of a steam that has
  already started. Your steam time is set once the DE1 is idle.
- **A recipe's shot doesn't start after you leave its step** — if you tap
  Start and then skip, pause or end while the profile is still on its way to
  the DE1, that start is cancelled. Coming back to the step takes a new tap
  (#856). Android and web.
- **Start steam waits for its own time** — a recipe's Steam step starts only
  once the DE1 holds the step's steam time. On a sleeping DE1, Crema asks you
  to wake it first instead of steaming for the old time. A Top up that didn't
  start no longer offers Try again, which could steam for the full time (#856).
  Android and web.
- **Shots made while the shot history can't be opened** now stay in sight after
  a restart. They were safe before, but History showed them again only once it
  opened. When Crema couldn't tell which history file was the right one, such a
  shot's coffee also never came off its bag for good; now it does (#860).
  Android.
- **An edit made just as the shot history opens again** is kept. Crema could put
  the shot back as it was before the edit (#860). Android.
- **A bag given later to a shot that waits for the history** is charged for it,
  as it would be otherwise (#860). Android.
- **The recipe editor names the grinder** — the note about grinder settings for
  a grinder you don't have showed an internal code; it shows the grinder's name.
- **Imported recipes keep their grind** — the grind in a decaid, Decenza, DSx2
  or xBloom file goes into the recipe's notes, with the grinder's name.
- **A friend's recipe with a newer step imports** — the step is kept as it is,
  and the preview says that Crema will skip it; it used to be refused after the
  preview. A file of more than 100 steps, or with numbers no machine could use,
  is refused.
- **A shared recipe's own profiles come back as they were** — with stop on
  weight, auto-tare, roast, tags and a yield set as a ratio, and all of them
  when the recipe has shots on different profiles. A profile file keeps the
  ratio too.
- **A shared recipe leaves your library's ids at home** — the grinder goes by
  its model and name, a cup by its name and weight.
- **DE1 firmware updater:** a download that was still running when the updater
  was closed could replace the firmware picked after reopening it, so the last
  step could name one build and install another. The last step now shows and
  installs only the build that was downloaded for it. Android and web.
- **DE1 firmware updater:** it asked you to finish the recipe first when a recipe
  was only picked, or already over. Now only one that is running or paused holds
  the update off. Android and web.
- **Hot water after the shot** — it now starts by itself after a shot that
  Crema stopped on a real DE1. The check for who stopped the shot was too
  strict (#864).
- **The scale's Next step works in recipes** — a scale button set to Next step
  moves a recipe's hand step on, on Android and web (on web it did nothing).
  While a shot, steam or water step waits for the machine, the press is refused
  and says so ("Press Steam on the machine, or Skip on screen"), so a stray
  press never skips the milk; a paused recipe refuses it too. With the DE1
  asleep it still moves a recipe that doesn't use the DE1, such as a pour-over
  (#865).
- **A shot captured on Android replays with its bag, grind and grinder** — the
  capture now ends with the same shot-context line web writes, built by the
  core, so replaying it restores the shot's selections and brew settings
  (#872). Android, web.
- Web shot dose edits now update eligible Visualizer and Decent copies, as
  grind edits do. Visualizer annotation PATCHes include the shot dose on
  both web and Android; Android manual brew edits remain local-only (#899).
- A rejected manual brew edit no longer changes the bag’s remaining coffee.
- **A tag edit can no longer wipe the tags added on Visualizer's website** —
  when Visualizer sent a shot's details without its tag list, web read that as
  "no tags" and the tag edit replaced the website's tags with Crema's own.
  The tag edit now waits and tries again later (#906). Web; Android already
  did this.
- **Containers after a tare** — a glass or jug you pick after taring the scale
  now shows what's in it, instead of a number too low by its own weight. After
  you take a tared container away for good, a different one you put on is
  recognised without taring the empty scale first. And pressing the scale's own
  tare button with a container on no longer throws its weight off: if Crema
  can't tell what was zeroed, it shows the plain weight until you pick the
  container again (#925).
- Keep start-on-pour waiting visible and prevent scale drift after a reached target from delaying a recipe timeout.
- **A restored device no longer re-imports shots you deleted** — the list of
  deleted shots now travels in backups, and a restore adds it to the device's
  own, so importing the same archive again on a new or restored device
  doesn't bring a deleted shot back (#944). An import now says how many
  deleted shots it left out, and Android no longer says "No beans found in
  that file" when the only shots in it were deleted ones (#729). Android and
  web.
- **A remote's cup change right after a profile pick is no longer lost** — on
  the device holding the machine, a paired remote's brew-temperature, dose or
  yield change that came right after a profile pick could land on the profile
  before and then be cleared by the pick (#950). Android.
- **A reconnect no longer puts a just-woken DE1 back to sleep** — when the
  Bluetooth link dropped and the DE1 was slept and woken at its button (or a
  Bengle slept on its own timer and was woken) before Crema reconnected, the
  idle timer could sleep it on the next check. A reconnect that finds the DE1
  awake now starts Sleep after afresh, as decaid and Decenza do. The 2-hour
  limit on a wake nobody is watching still counts from that wake, however
  often the link comes back. Android and web.
- **Editing the schedule keeps a wake that is waiting for the DE1** — a wake
  or sleep time that came due while the DE1 was unreachable or busy is no
  longer dropped by an edit that keeps that time, however many edits there
  are. Moving, disabling or removing it still drops it. Android and web.
- **Scheduled wake and sleep follow what the DE1 does** — a sleep time that
  finds the DE1 already asleep no longer sleeps it again after someone wakes
  it at the button; a wake or sleep lost with the Bluetooth link goes out once
  more when it reconnects; a sleep time never goes out while a shot or steam
  you started is on its way, and someone starting one at the machine cancels
  it; and a wake due as Sleep after runs out wins. Android and web.
- **A Sleep is no longer repeated after you wake the DE1** — waking it right
  after Crema's power button, a notification or the widget slept it no longer
  gets a second Sleep a minute later. A Sleep or Wake you ask for while the
  DE1 is out of reach now replaces a scheduled one at once, a Sleep waiting
  for the DE1 is dropped when you open Crema or the link drops, and none is
  sent once its time is up. Android and web.
- Android's clock screensaver has its own independent, editable idle delay.
  The brewing-only screen hold stays available on both Android and web.
- **Erase all data signs Crema out of Visualizer and Google Drive on their
  servers even when you leave the app straight away** — the sign-in was
  removed from the phone, but if the app closed before the erase finished,
  its grant stayed live on the server until it expired. Crema now ends it
  either way (#964). Android.
- Android library imports keep photo files and their references together when
  a photo is cleared during import, and report archives with too many files
  as over the import limit rather than unreadable.
- **The widget's last tap wins** — tapping Sleep on the widget right after
  Wake (or Wake right after Sleep) no longer does the first one anyway: the
  newer tap replaces it at once, even before Crema reaches the DE1, and if
  the first is already on its way the other follows as soon as the DE1
  answers. Keep awake cancels a Sleep now that is still waiting. Android.
- **Background windows always end** — a background wake window now ends
  after 4 hours whatever the DE1 is doing, and a refused background start
  no longer leaves the keep-alive switched off until a setting changes.
  Android.
- **One Sleep, and only the newest** — "Sleep after" now sends its Sleep
  once and never retries it, so a Sleep that didn't land can't put the DE1
  back to sleep after you (or the schedule) woke it. A power-button Sleep
  waiting for a profile upload is dropped when you touch Crema or wake the
  DE1. Android and web.
- **A grinder that connects during a DE1 firmware update stays connected** —
  Crema's first message to it was dropped, so it looked silent and Crema
  could stop reconnecting to it. The message now goes out when the update
  ends (#969). Android and web.
- **Flow calibration after going back to an older Crema** — if an older
  build couldn't read a profile's last calibration check, it could count the
  shots that check had already used a second time and change the flow
  multiplier again. Those shots are now left out, and the profile's next
  check uses only shots made from then on (#970). Android and web.
- Restore now tells you when a flow-calibration merge was declined and keeps
  this device’s calibration untouched, rather than reporting it as merged.
- **Editing a replayed shot's dose, or a remote's copy of the hub's shot, no
  longer changes the bag** — those shots never took coffee from it (#978).
  Moving one to another bag now changes neither bag, even when it records
  grams as taken. Web. Android shots now keep where their dose came from, so
  a backup and an export keep it too.
- **A shot detail's Save no longer writes over a newer edit** — a field you
  changed and put back isn't saved, and if a field you changed was changed in
  another tab or on another device meanwhile, Save says so and saves nothing
  until you press it again (#978). Android and web.
- **Saving a shot's dose no longer gives grams back to a deleted bag**, and a
  bag-empty prompt after a Save reads where the bag ends up (#978).
- **Scale pairing (web)** — Both phone and desktop show Brew and Dose roles,
  their remembered identities and separate Pair, Reconnect, Choose another,
  Disconnect and Forget controls. Explicit browser chooser selection confirms
  only the requested role; the other role's device cannot be taken and a
  cancelled or failed selection keeps remembered assignments (#989, #990).
- Android: Crema now asks an Acaia scale for a larger Bluetooth packet size when it connects. Acaia says a scale can connect and stay silent until an app does this.
- **Acaia scales set to ounces** — an Acaia set to ounces was read as grams, so
  36 g showed as 1.3 g and a shot never stopped on weight. Crema now shows and
  stops on the real grams (Lunar, Pearl, Pyxis, Umbra, Cosmo and Onyx). It
  can't tell on an Acaia whose name it doesn't know until the scale reports its
  unit. Not yet tried on a real scale. Android, web.
- **Acaia weights and units** — a weight that Acaia flags as steady or
  changing is no longer read as negative. Crema now asks a Pyxis, a Cinco or
  an Acaia it can't name whether it is set to ounces, so its weights are read
  right from the start. Not yet tried by us on a real scale. Android, web.
- **A pinned mains frequency stays pinned on Android** — 50 or 60 Hz now
  survives a restart and a disconnect, and travels in Android backups (#651).
- **Calibration waits for a quiet machine** — a calibration is refused
  until the machine's state has been heard on the current connection, and
  while a steam, water, flush or shot request is still on its way, so it
  can't land as a flow starts (#631).
- **Android Free up space** — the age choices wrap on narrow screens so the
  full months and years labels remain readable before deleting history.
- Android: History keeps its rows on screen when it's opened just after the app
  starts, and when a filter changes. They could vanish for a moment while the
  list was read again. On a remote, the dose no longer steps back when two
  quick taps change it.
- **Charging keep-alive** — the wake lock now lasts at most two hours per
  awake stretch, including grace, and resumes immediately when the DE1 wakes
  (#822, #976). Android.
- A DE1 that was off for a few minutes while Crema stayed open, and later lost its connection for a moment, now reconnects. Crema went on showing it as connected without live data, didn't stop a shot at its volume and didn't save it. The scales, grinder and thermometer now also reconnect at once after such a drop. Android.
- **Android phone editors** — navigation requested elsewhere in the app now
  asks before discarding unsaved edits, just as on tablets.
- **Android phone Settings** — the Notifications summary reflects Android's
  permission and channel settings and Crema's switches without opening the
  Notifications section.
- Android portable backups use one history cut for recipe runs and shots.
  Every shot is backed up, including shots of a recipe still in progress; that
  recipe's run record follows in the first backup after it closes (X42).
- **A recipe's profile is the one Brew shows** — with a recipe ready, Android went on naming the profile picked before it. A reconnect or a relaunch then sent that profile to the DE1 and ended the recipe, and Coffee ran it instead of the recipe's shot. Brew, the widget, Home Assistant and paired remotes now name the recipe's profile, and the recipe goes on (#1396). Android.
- **After a recipe, Brew shows the yield the DE1 will pull** — once a recipe ended, Brew went on showing its yield, though the DE1 had the profile's own again (#1396). Web and Android.
- **Only a pick or End leaves a recipe** — a bag picked between a recipe's steps ended it by loading the bag's own profile, and deleting the recipe's profile took its stop weight off the shot. The recipe now keeps its profile and its stop weight, and says when a bag's profile wasn't loaded (#1396). Web and Android.
- **Android editors ask before dropping edits on every way out** — a tab or
  status-chip tap on the tablet, Duplicate in the profile editor, the brewing
  method editor and the Log-a-brew form now ask "Discard unsaved changes?"
  (#684). **Free up space and Erase all data finish on disk** even when the
  app closes partway (#760), and leaving and coming back during an erase
  can no longer let it wipe data you restore meanwhile. **Bag photos set aside by the folder move come
  back** to bags that still have one, and a removed photo stays removed
  (#730). **A Visualizer shot deleted on the website stops retrying its tag
  changes** (#907). Android.
- Android’s Bluetooth menu and Devices distinguish Brew and Dose scales, remember their separate identities, and offer explicit pairing, reconnect, disconnect and forget actions. Selecting a physical scale confirms only that role.
- **Leaving the app from the screensaver no longer wakes the machine** — on
  Android a swipe over the screensaver (the home or back gesture) counted as
  a tap: it cleared the saver and, with "Wake machine with screensaver" on,
  woke the DE1. Only a tap clears the saver now, and Back leaves the app
  without clearing it. A tap now wakes the machine only from a sleep
  Crema's own idle timer sent; a sleep you started on the machine or in
  the app stays asleep until you wake it with the power button.
- **Android screen hold** — touch events no longer restart the screen-hold
  calculation or reapply the window flag; the idle deadlines are unchanged.
- **Bean archive fixes** (#704): a Beanconqueror photo is named by what it is
  (`.png`, `.heic`, …) instead of always `.jpg`; web archives and backups
  store photos instead of compressing them again; the import summary says
  that Beanconqueror's barista-mode brews aren't imported; a library file
  with more records than its header lists is refused with those words, not
  as incomplete; on Android, a Crema library file whose name lost its
  extension still imports, a shared file is no longer removed while the
  receiving app may still be reading it, a photo set on a bag during an
  import is never overwritten by it, and an archive is read the way the web
  reads it (an entry the import doesn't need is never unpacked). Android and
  web.
- **Bags and grinders can be changed while a recipe shot is saved** — picking a
  bag or a grinder, or saving, archiving or deleting a bag, could be refused or
  close the app while a recipe saved its shot, and for longer when it couldn't
  be saved (a full disk). Now each works as at any other time. Android.
- **Bags and grinders change as usual while a recipe shot is being saved** —
  picking one, and saving, archiving or deleting a bag, no longer has to wait
  for the shot. Web.
- **The bag editor keeps a typed weight that can't be saved yet** — while a
  shot is still being saved, it stays open with what you typed. Web.
- **Undo of a discarded shot keeps a grind saved since** — with "Save each
  shot's grind to its bag" on, the shot's older grind no longer replaces it.
  Web.
- **Bean archives** — web refuses archives with more than 20,000 directory entries, matching Android.
- **Bean import** — the preview totals wrap on narrow screens so every count is visible.
- **A recipe on "the bean's profile" starts its shot** — Start was refused
  because the shot had no profile. It now uses the profile linked to your
  bag, else the one saved in the recipe, else the one selected on Brew
  (#1488). Web and Android.
- **Roast level to and from Beanconqueror** — Beanconqueror rates the roast
  from 0 to 5 in half steps, Crema from 1 to 10, and the number was copied as
  it was. An import now doubles it and an export halves it. Files Crema
  exported before still import with the right level. Android and web.
- **Bengle pump and front switch messages** — Crema now says when a Bengle's
  front switch is off, when a pump reports a problem, and while the machine
  zeroes its pumps, instead of showing it as ready. Not yet tried by us on a
  real Bengle. Android, web.
- **Bookoo Mini on firmware 1.5.1: display mode** — picking a mode in the
  scale's settings now also works while the scale is in its new single weight
  mode, which you can pick too. Android and web.
- **Bookoo Ultra on firmware 4: auto-stop** — the "Timing" row is now called
  "Flow rate", as on the scale. Android and web.
- **No timer commands to a Bookoo in single weight or ESP auto mode** — a shot
  now leaves the timer alone on a Mini in single weight mode and on an Ultra in
  ESP auto, which runs its own, as it already did in weight mode. Android and
  web.
- **No false "Crema recovered from a crash"** — closing or updating Crema
  within seconds of opening it no longer counts as a crash at the next start;
  real crashes still do. Diagnostics and crash reports now list how the last
  few runs ended. Android.
- **A scale that catches up no longer stops the shot early** — when a scale
  stalls for a moment and then delivers its missed readings all at once, or
  sends them in bursts, those readings land milliseconds apart and read as
  a huge flow. Stop-at-weight could end the shot at a fraction of the
  target. Readings that arrive closer than 50 ms are now treated as one.
- **Stop on weight waits for the scale's tare** — when the tare at the start
  of a shot isn't seen landing (the scale ignored it, or took seconds), the
  weight stop stays off until a reading shows the scale zeroed, instead of
  counting what was already on the scale as coffee and stopping early. A tare
  that lands late brings the weight stop back; one that never lands leaves
  the shot to its volume limit or backstop.
- **"This cup" no longer covers the profile's name on a phone** — the chip
  sat on top of the name in Brew's header, so neither could be read and a
  tap on the name opened the chip. It now sits below the header. Android.
- **Archived bags left out of Quick Controls favourites** — Android's
  favourites strip shows only live bags, as web's does, so a tap can't make
  a finished bag active (#647).
- **A descale stopped at the DE1 no longer counts as finished** — Crema's log
  said a descale had finished even when it was stopped early at the group
  head. A descale always takes the same time, so one that ends well short of
  it now reads as cancelled. When the connection drops during a descale, or
  Crema connects near its end, the log says it ended, not that it finished.
- **Dose scale** — a weight that doesn't change stays "Steady". It flipped
  back to "Weighing…" whenever a scale's readings came at an uneven pace.
- **A weighed dose stays weighed after a relaunch** — a dose the scale
  weighed before Crema knew the time of day was given a made-up time, so
  after a restart it counted as decades old and became a typed dose, and the
  shot recorded its dose as typed rather than weighed (#788). Android and
  web.
- **Erase all data** — also deletes the camera's original of a bag photo,
  shared shots, recipes and damaged files, and what an interrupted backup,
  import or restore left behind. A bag photo's original now goes as soon as
  the photo is stored (#1476). Android.
- The learned stop-on-weight model is no longer overwritten by a replay or after the app recovers from an internal error, and a tab that takes the machine link no longer saves an older model or flow calibration over what another tab learned.
- Restoring a backup in Merge mode now adds the backup's flow calibration history to this device's instead of keeping only one of them. A backup whose flow calibration can't be read now restores everything else and keeps this device's.
- Exported and uploaded shots keep the last good scale weight across a gap in the scale's readings instead of dropping to zero.
- Flow calibration counts the water from shots whose first machine reports were lost, and an aborted shot that isn't saved no longer adds a calibration row.
- On a remote, the weight estimate uses the hub's learned model, and Settings shows it.
- **A bag's espresso grind no longer stands in for a hand brew** — logging a
  pour-over or AeroPress no longer pre-fills the bag's espresso grind, and
  Brew no longer offers a logged pour-over's grind as the bag's last espresso
  grind. A bag keeps one grind per grinder and brew method family (#833).
  Android and web.
- **Brew wakes and heats the machine again, the same on every DE1** —
  Coffee, Steam, Water and Flush look and work the same whether or not the
  machine has a group head controller, greyed only while the DE1 is
  disconnected. A tap always sends, as in the Decent app, so it wakes a
  sleeping DE1; a machine that starts only from its group head lights the
  button and waits for you to press it there. Brew no longer sits on
  "Checking the machine…" when the controller can't be read. If a tap hasn't
  started after 5 seconds on such a machine, Crema says so quietly, with no
  "Try again" (#808, #811). Android and web.
- **The pre-shot flush and the flush after steam run only on machines that
  take Crema's start** — on a group-head machine, or one whose controller
  wasn't read, they'd light a button nobody pressed (#808, #811).
- Brew no longer shows the espresso cup’s “This cup” changes while a hand brew, or another recipe with no shot, is picked. They are back when you pick a profile or a recipe with a shot. Web.
- **Hot water "× the shot" follows the shot you pulled** — with no cup scale, a
  recipe's hot water and its history now use the grams the shot was stopped at.
  A dose, a used-up weigh or the next shot's profile no longer changes them
  afterwards (#1362).
- **A shot after a hand brew keeps its own dose** — the coffee weighed for the
  hand brew no longer counts for the shot, in any order of steps (#1362).
- A recipe made only by hand shows the scale's weight on Brew before Start and after Done, on the Android tablet and in the web app, so you can tap it to tare. The Android phone already did.
- **A shot whose first state reports were lost stops closer to its target**
  — with no scale, or a scale that can't be trusted, the flow estimate now
  counts the water the machine poured under pressure before the app heard
  the shot start. It still never stops before the cup (#897).
- When a device loses its connection, a start, a tare, a timer command or a
  setting on its way to it is no longer sent seconds later, once the device is
  back. A stop is sent after the reconnect only if the same pour may still be
  running. Android.
- **A cup put on after the tare is no longer saved as coffee** — when Crema
  zeroed the cup itself, because it went on just after the shot's tare or
  because automatic tare is off and the scale knew the cup, the shot stopped at
  the right weight but could be saved with the cup's weight added, 236 g for
  36 g. The saved weight and the number on screen while the last drips land are
  now the coffee's alone (#1473). Web and Android.
- **A guided brew lets the screen sleep from a 15-minute step on Android too**
  — a step of exactly 15 minutes kept an Android screen on while web let it
  sleep. One rule now decides for both (#636). Android and web.
- **A stop pressed while the DE1 heats survives a dropped connection** — if the
  connection dropped before the stop arrived and came back with the DE1 still
  heating, the stop was forgotten and the shot could start. It is now sent
  again. The same goes for hot water, and for steam that heats again partway.
- **A stop no longer reaches the next shot after a dropped connection** — a stop
  pressed just before the drop, or while disconnected, could end a new shot
  started at the machine in the meantime. It now goes only to the shot it was
  for, or when Crema can't tell the two apart. A stop pressed once the
  connection is back is always for the shot running then.
- **A scale that reconnects mid-shot isn't tared for the old connection** — a
  tare or timer start that got no answer before the scale dropped could be
  tried again once it was back, zeroing the coffee already in the cup. Now it
  isn't. If that tare was the shot's own, the shot ends by volume or time, not
  weight.
- **No late start after a dropped connection** — a shot started from a scale
  button while the DE1 was disconnected could begin by itself once it was back.
  It is now refused, and Crema says that the DE1 isn't connected.
- **No late flush after steam** — with the automatic flush after steam on,
  steam that ended while the DE1 was disconnected started a flush on
  reconnecting. Crema now flushes only when it saw the steam end.
- **Merge restore keeps deleted shots deleted** — a shot deleted since the
  backup was made no longer comes back on Merge, even when its row is gone:
  the deleted-shots list leaves it out and the report says "N deleted shots
  left out", as Beans import does (#956). Replace still restores everything.
  Android and web.
- **Merge restore never drops a shot that wasn't deleted** — the deleted-shots
  list now records each shot's id, so a shot from the same second as a deleted
  one still comes back. Deletes recorded by earlier versions only match a shot
  at that exact time. If the list can't be read, Merge is refused with a
  message, and Replace still works. Android and web.
- **Calibration and SAW data** — if a damaged model cannot be copied aside, later saves leave the original intact on Android and web. On Android, saves wait until the stored model has been loaded and checked at startup.
- **The ratio fits on the phone's Brew card again** — with a dose from the dose
  scale, the "weighed" badge pushed it off the right edge. The badge is now on
  the line below, next to the scale's name. Web.
- **Picking something else really leaves an armed recipe** — a recipe that was
  ready but not started, picked here or on a paired phone, stayed ready after
  you picked another, and the next shot was saved to it. That shot is now a
  plain one (#1286). Undo selects the recipe again; press Start to make it
  ready. Android.
- A profile picked on a paired phone is now what the tablet's Brew shows, also
  when it showed a recipe (#1226). Android.
- "Start from this shot" changes nothing at all when something is being made,
  and can leave a recipe between its steps, with Undo (#1226). Android.
- **No empty recipe in History when you pick another profile** — a recipe gets
  ready again after each cup, and picking another profile then added a
  "Partial" recipe with nothing made. Rows already there stay (#1226). Android
  and web.
- A profile you edited while a recipe using it was ready no longer goes back to
  its old values on the DE1 when you leave the recipe (#1226). Android and web.
- A pick while a shot, steam, hot water or a flush is about to start is refused
  and says what to finish first, as during the shot itself (#1226). Web, and
  steam, hot water and flush on Android.
- **Picking something else really leaves a recipe** — pick another recipe, a
  profile, or "Start from this shot" while a recipe is ready or between two
  steps, and the recipe ends at once: a later pour or shot no longer counts for
  it. This also goes for a profile you save as new and for a recipe you save or
  duplicate on Brew. Undo selects the recipe again and leaves Start to you, and
  no longer replaces a profile you picked since (#1226). Web.
- **"Start from this shot" is all or nothing** — while something is being made
  it changes nothing and says what to finish first (#1226). Web.
- On the web, the recipe app (still switched off) can now start in a real tab: the page no longer blocks its own recipe captures. Edits to bags and shots work between captures and wait while one is being saved. Only one tab at a time runs the recipe app: a second tab says Crema is open in another tab and changes nothing.
- Backups made on the web now keep the curve and profile of shots recorded by the local recipe capture (not yet switched on), so restoring that backup with Replace brings them back. On both apps, a backup waits until a recipe shot has finished saving, so a shot and its bag balance always come from the same moment. Replace is refused while a recipe is still running, before anything is changed, and Erase all data now also removes recipe shots that were still waiting to be saved.
- Local recipe capture (not yet switched on) stores each finished shot in a durable inbox before the engine lets it go. Shots pulled while an earlier one is waiting to be saved are no longer lost if the app is closed, and the web app keeps recording them instead of stopping. An aborted shot with no saved row no longer holds up the shots after it on Android, and each shot keeps the dose it was pulled with.
- **Shots around a recipe always reach History** — a shot pulled at the group
  head after you ended a recipe early could go missing. Any shot a recipe
  can't be saved with is now kept as a plain one, recipes carry on, and stop
  at weight keeps working. On Android, shots a stuck version held back appear
  when you open the app again. A web app that stopped at "Failed to load the
  core" opens, but shots pulled while it was stuck were never recorded and
  can't come back (#1187).
- Closing the local recipe capture route (not yet switched on), for example by erasing all data, now hands the engine back to ordinary shot recording: it stores the finished shots it saw first, and no longer leaves later shots queued for a capture that has stopped.
- **A note typed while a recipe is still saving is kept** — on Android, a
  rating, note, pin or other edit of a shot in History could be lost without a
  word when a recipe's last step was still being saved. It now shows at once,
  waits its turn and is saved after it, even if saves are failing and Crema is
  closed in between (#1297).
- On Android, a recipe newly marked as a favorite goes after the ones you
  already have instead of tying with the first.
- Local recipe capture (not yet switched on) now stores each finished shot once, under the engine's own id for it, so a lost acknowledgement can no longer save or debit it twice. A shot recovered after the app was killed is no longer saved again, and Android now finishes such a shot when it starts, even with no recipe open. Bag edits, shot edits and shot deletes wait while any shot is still waiting to be saved. When 64 shots are waiting, the next one is taken in as soon as room frees up, and the cup change of a shot pulled outside the recipe is saved together with that shot, so it is no longer lost, even if the app is killed. On the web, a tab whose recipe another tab has moved on refuses its shot instead of saving it, while a tab whose own bag update failed still takes in the next shot. A restore that meets a shot still being saved no longer hangs: its last clean-up runs once that shot is saved, even after the app restarts.
- **A tap on a running recipe is no longer lost** — Next, Skip, Back, Pause
  or End could do nothing but show an internal message when the tap met the
  app's own clock, or "The recipe is busy" right after a shot or hot water
  while that was still being saved. The tap now waits and is taken. If the
  recipe has moved to another step meanwhile, the tap is refused with "That
  has already moved on" and the next step stays as it is. Android; the last
  part on the web too.
- Under the local recipe capture route, every recordable shot completion now carries its own native identity, claimless shots too, even when nothing else is queued, so a later shot can no longer replace a claimless one waiting behind a blocked consumer.
- After a recipe is done on Android, the next cup starts when you pour, as its page says. Before, only Start worked.
- Only a recipe whose first step is a pour or a bloom starts by itself. One that begins with any other step now waits for Start, in the web app too, where any weight on the scale could start it.
- While a recipe asks you to lift the cup or tare, the weight on Brew is the brew scale's even with a dose scale connected, so a tap tares the right one.
- On the Android phone, a recipe made by hand that weighs on the dose scale no longer shows that weight twice before Start.
- **A recipe's buttons always match the step it is on** — now and then a
  tap was refused as "Not on this step", because an older state had
  replaced a newer one on screen. Android.
- **A recipe tap the machine can't take yet is only a message** — on the web,
  tapping Start while the shot before it was still settling stopped the app
  and kept that shot out of History; on the web and Android, Back, Redo or
  Mark done while the DE1 steamed stopped recipes until a restart, as did
  **Not part of this recipe** on Android. Crema now says what to finish
  first, and everything else goes on (#1187).
- **A recipe's steps flash and sound again.** The step card lights up when a step
  is about to end, when it ends and when the next one starts, as the guided
  brew's did, whether sound and vibration are on or off. The sounds and
  vibrations for the next step and for a finished recipe are back too. Android.
- **A recipe's steps flash and sound again** — on the web, the step card lights
  up when a step is about to end, when it ends and when the next one starts, as
  the guided brew's did, whether the sound is on or off. With reduced motion
  set, it changes colour for a second and holds still. The sounds and vibrations
  for the next step and for a finished recipe are back too, and a recipe's
  sounds play when they are turned on in Settings, whichever page is open
  (#1457). Web.
- On the web, a recipe's big button stops the machine while its shot, hot water, steam or flush runs.
- A shot pulled while the shot history was lost or couldn't be opened keeps its curve when the history is recovered or opens again. Web.
- **A remote's cup edit no longer flicks back to the old value** — after the
  hub accepts a dose, yield or temperature change, a remote keeps showing it
  until the hub's cup with the change arrives (#915).
- **A refused edit on a remote shows the hub's cup again at once** — not at
  the hub's next update, so a remote never shows a target the hub won't stop
  at. Android.
- **A paired remote's "This cup" chip and `g | 1:x` toggle work**: the chip
  showed nothing on a remote, and the toggle did nothing there. A ratio's ↺
  on a remote also gets its Undo. Android.
- **A remote no longer shows a scale its hub has lost as connected** — while
  the hub looks for a brew scale that is off or out of range, its remotes say
  so and drop the last weight, and they pick the scale up again once the hub
  has it back. Android.
- **A remote no longer says it's connected to a machine its hub has lost** —
  while the hub looks for a DE1 that is off or out of range, its remotes say
  the hub isn't connected to the machine, instead of "Connected through"
  beside "Not connected". On a phone's Brew the group temperature also keeps
  its line, and the hub's name is shortened instead. Android.
- Android: compact display idle controls on wider screens, show the screensaver at its configured idle deadline, and explain Android-blocked notification channels and how to unblock them.
- **The screensaver goes when the machine starts something** — a shot, steam,
  hot water or a flush begun at the DE1 left the screensaver up until you
  tapped the screen. It now goes on its own. Nothing is sent to the machine,
  and the screen-off timers are unchanged. Android and web.
- **Scales reconnect, and a stuck connect has a way out** — a scale or DE1
  connect that timed out used to end its reconnect loop silently, so a scale
  that was asleep or out of reach rarely came back. It is now a failed
  attempt that is retried; scale re-connects wait for the scale to advertise
  first, as the DE1's do, and a connect or service discovery that never
  answers is cut off after 20 s. While a scale is connecting or
  reconnecting, Retry now, Choose another and Forget stay offered for both
  the brew and dose scale (Forget still asks first), and Retry now starts a
  fresh attempt at once. A dose scale that goes silent is now dropped and
  reconnected, as the brew scale is. Android. On web, a remembered scale
  that was off at launch is tried again every minute, a scale that is
  connecting can be cancelled, and service discovery can no longer hang.
- **Scale assignments** — Forget asks for confirmation for both brew and dose scales on Android and web. On Android, a confirmation no longer forgets or cancels a scale paired while the question was open.
- Web: Display unit shows only for a scale Crema can switch to ounces, the Decent Scale. For a Skale, Eureka, Solo, Difluid or Hiroia, picking oz changed nothing on the scale.
- Web: Auto-sleep on a Bookoo is a number of minutes, as on Android. Its switch could not turn auto-sleep off.
- A Decent Scale used as the dose scale shows its buttons after the first press.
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
- **The weight tile on Brew works the same for a recipe as for a profile** —
  on a recipe's page, tapping the weight did nothing. Before Start and after
  Done it now tares the scale it shows, as on a profile's page. While a recipe
  runs, a tap that can't tare says why, and the weight, its label and its scale
  are the same on phone, tablet and web.
- **Sharing's counts no longer stick at 0 on Android** — the "shots without
  telemetry" and upload counts in Settings ▸ Sharing could read 0 after the
  history loaded, until something else changed (#887).
- **Shot captures, tidied** (#885).
  - On Android, the captures zip is written straight into the file you pick, instead of being built in memory first.
  - A capture is no longer written for a shot deleted (or erased) a moment earlier.
  - "Raw captures to keep" now says it limits the shots' own captures too.
  - On web, two shots finished in the same second both go into the captures zip instead of one replacing the other.
- **Quieter Bluetooth during a shot** — a grinder, dose scale or thermometer
  that lost its connection no longer keeps Crema scanning for it while a shot
  runs; Crema looks for it again once the shot ends. Android.
- **"Start from this shot" sets up the bag too, every time** — now and then
  it loaded only the profile and grind, and a bag picked by hand could be
  refused the same way, with "A recipe shot is still being saved". Android;
  on web, the bag was left out if the machine started something at that
  moment.
- Quick Controls shows an armed recipe’s Steam step right away. With no scale
  connected it could stay hidden until the DE1 next reported something. Android.
- **Stop conditions are the shot's** — the tablet's Stop conditions card
  counted the water from steam, hot water or a flush toward the shot's volume
  stop, during the flow and after it. The card now leaves the page while one
  of them runs, and comes back with the last shot's volume. Android and web.
- **Tablet rail** — every item stays whole when a banner or a short window
  leaves less room, however many devices have a dot under it; the Settings
  label was cut off under the backup banner. Android.
- **Timemore Dot tare and timer** — tare, the scale's timer and the set-up on
  connect now use the commands Timemore published; the old ones had a wrong
  checksum. Crema also shows the Dot's battery, puts it back to grams if its
  unit button switches it to ounces, and no longer loses a reading that
  arrives in two parts. Not yet tried by us on a real Dot. Android, web.
- **No timer commands to a Bookoo in weight mode** — weight mode has no timer
  and ignores them. Crema now asks a Bookoo Mini or Ultra its mode when a shot
  starts and, in weight mode, leaves its timer alone. An Ultra's timer is no
  longer reported as unresponsive there. Every other mode works as before.
  Android and web.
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
- **Undo of a discarded recipe shot** — keeping the last shot of a recipe that
  starts with a hand brew takes the brew's coffee off the bag, and no longer
  blocks every later recipe save. While something is still being saved, Undo
  says so and stays, to try again. Android.
- Changing only the dose or yield no longer uploads the profile to the DE1 again: the machine never gets either, and the repeat upload made a Wake or a shot start wait.
- **Upgrading from v0.13.0** — **Show in Devices and the rail** (Devices >
  Grinder) stays on after the upgrade and when a v0.13.0 backup is restored.
  The backup reminder no longer says your shots aren't backed up when an
  earlier version saved a file without noting it (#843). Android.
- **Settings from v0.13.0** — a v0.13.0 web backup with the screensaver off
  restores with it off, and **Show in Devices and the rail** (Devices >
  Grinder) stays on after an upgrade or a restore (#841, #843). Web.
- **Cup ledger** — a momentary knock on the scale before a shot completes
  no longer inflates the Beverage entry or prevents recognizing the returned
  cup. Android and web.
- **Bag photos from another device** — a bag restored from an Android backup,
  or from another browser where its photo was picked in the bag editor, shows
  its photo and takes it into the next backup. Bags restored from Android
  before get theirs back at the next start, when the photo is still in the
  browser. A Replace from a backup without a bag's photo no longer shows an
  older one (#704). Web.
- **Web reconnects wait for the device, one connect at a time** — after a
  drop, the web app's automatic reconnect attempts now wait up to 10 s for the
  scale or DE1 to advertise before connecting, instead of connecting blind to
  a device that may be off (Retry now and coming back to the tab still connect
  at once; every fifth quiet wait, or a browser that can't watch, still tries
  a direct connect). Connects and service discovery across devices take turns,
  the DE1 first, so two scales and the machine no longer stall each other.
- **Quick Controls on the web shows the whole message about your grinder** —
  such as "BOOKOO Motto 80 set to 1200 rpm" with its Undo, on a line of its
  own under Dose | Grind. It was cut off after a few letters. "Following
  paused" and "Use BOOKOO Motto 80" moved there too (#1203).
- When a device loses its connection, a command still waiting for it, or given
  while it reconnects, is no longer sent once the device is back: a start, a
  tare, a timer command or a setting. A stop is sent after the reconnect only if
  the same pour may still be running. Web.
- **A recipe's current step stays on screen on a phone** — while you make a
  recipe by hand, the card with the step's words, time and buttons is now above
  the list of steps. A long list pushed it off the screen. Web.
- Web backups use one history cut for recipe runs and shots. Every shot is
  backed up, including shots of a recipe still in progress; that recipe's run
  record follows in the first backup after it ends (X42).
- **Web recipes match Android before the recipe boot turns on** — one
  Start arms and starts a recipe, and the button says Start throughout.
  Before it runs, Brew shows one card with the recipe and its steps, with no
  0:00 clock and no second "Ready". When it finishes, the Done card takes the
  runner's place with the recipe's name, its total time, each step's time,
  the History row's rating (rate it there), Notes in History and a close
  button; it stays until the next cup starts or it is closed. Every Library
  recipe card, built-ins too, has Make it now as its main action, with the rest
  (Duplicate to edit, Make default, Hide or Delete) under ⋯, and phones show
  one "New recipe". A recipe brew's History row no longer reads "logged" or
  shows a lone "—" when it has no bean. Web.
- **Android starts again** — since the home-screen widget came in, nightly
  builds closed as soon as they opened. Your shots and settings weren't
  touched. Android nightlies only.
- Renaming or editing a bag that has no bag size no longer resets its remaining coffee to 0. Android, web.

### Security

- **Webhook settings are shared, and a restore asks before using them** —
  the webhook switch, URL and events are now shared settings that travel in
  a backup on both web and Android (#661). Restoring a backup never applies
  its webhook settings on its own: Crema shows the host the URL sends to and
  applies them only if you say yes. Declining keeps this device's settings.
  A URL with a hidden character, user info or a non-ASCII host is never
  offered. Web and Android check URLs with the same rule.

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
[0.14.0]: https://github.com/geota/crema/releases/tag/v0.14.0
[0.15.0]: https://github.com/geota/crema/releases/tag/v0.15.0
[0.15.1]: https://github.com/geota/crema/releases/tag/v0.15.1
