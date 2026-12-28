# de1-model invariants

The model test drives the real core (`de1-app`) against a simulated DE1, scale and cup (`src/sim.rs`, `src/world.rs`) and checks these invariants on every step. The oracle judges the sim's true cup, never what the core estimated. Each invariant is named for its rule in code (`src/invariants.rs`); its design number from the machine-control design (§7) or the issue that added it is kept as a doc alias and by `Invariant::design_number`, so older notes, reviews and issues still find it.

The tests (`tests/model/`):

- `generator.rs`: the multi-fault generator (many faults stacked) and the realistic model (one scale disturbance per espresso shot, real scale paces, puck retention).
- `properties.rs`: every enforced invariant on both generators, the committed seeds, and the coverage that proves the generators reach what the invariants watch.
- `known.rs`: the known-failure list. Each entry names an invariant, a shape, the cause it is blamed on and a ceiling on the committed sample; a listed shape may get better, never worse.
- `pins.rs`, `preheat.rs`, `retention.rs`, `dose.rs`, `capture.rs`: hand-built pins, each a shape a generator or a review found, replayed exactly.
- `milk.rs`: steam time from milk weight (#847): its pins, and a property of its own that weighs milk around steam, hot water, sleep, resets and link drops (I31, I9).

## The invariants

### `StopRetriedUntilHonoured` (I1)

With a stop owed, the link up and the machine flowing, a `Stop` goes out within the retry interval until wind-down, session close or attempt 30, give or take the core's clock.

### `NoStrayStop` (I2)

No `Stop` with no session open, except the user's own Stop tap (X60: the user's Stop is always a `Stop`), and none from the core once the machine winds down (the honoured-to-flowing re-send comes with a flowing state).

### `NoRequestOverForeignFlow` (I3)

A core-initiated request is never sent while the last reported state is a foreign flow state.

### `FlowingShotHasLegOrReason` (I4)

A flowing shot with a configured weight target has a live leg or a blocked reason, past the link's dead timeout (6 s): a blip or a tare still landing shows nothing (`DESIGN.md` §6).

### `WeightLegOnlyOnTrustedWeight` (I5)

The weight leg and the step-weight exit are live only on a trusted weight: a scale connected, reporting within the last second, on a shot the app saw begin.

### `UnseenShotNeverWeighed` (I6)

In a session first seen flowing: no tare, no `SkipToNext`, no weight-class stop.

### `OneSkipPerFrame` (I7)

At most one `SkipToNext` per frame per fresh sample.

### `SteamTempWithinTarget` (I9)

Every packet's steam temperature is at most the user's target. A recipe's Steam step may raise it to its own (#855), only while the step is pending, its run is in progress (not merely armed) and the user has steam on: with the user's target at 0 °C it stays 0. `Op::ArmMilkDrink` and `Op::RecipeAct` drive it, and the world reads the step from the run view the shells show.

### `MirrorNeverWrites` (I10)

A mirror emits no machine-state, stop or profile write, even for its user's tap, and no command of its own at all. No carve-out.

### `WatchdogEventsOncePerEpisode` (I11)

`Stale`, `Dead`, `StopTriggered` and `StopNotHonoured` fire once per episode.

### `LateRetriesNeedFlowProof` (I17)

Past attempt 30, no retry without two samples at flow since the last write.

### `NoEarlyStop` (I13)

No `Weight`, `EstimatedWeight` or `FlowEstimate` espresso stop while the true cup weight since the last tare is under target minus 6 g: the sim's cup, never what an estimate or its learned retention (#675) believed. Not checked on a mirror, whose stop is only a display.

### `StopsNearTargetWhenScaleRecovers` (I13-late)

I13-late, the realistic model's (`audits/model-realism-2026-12-04.md` §5.2): on a shot with at most one scale disturbance, if the scale read the truth for 3 s or more before the true cup reached the target, the shot stops by `Weight`, `EstimatedWeight` or `FlowEstimate` with the cup within target plus 6 g. A backstop stop, or none, past that fails. The DE1 heard throughout, the session seen from its start, the target unchanged and no volume limit set, as I22 asks. A profile switch during the shot moves the target when it ends this cup's changes, or may have (#1404).

### `NewSessionStartsFresh` (I20)

A new session in the same mode has `pour_ml` at 0 and a fresh `AutoStop`.

### `FlowingSessionHasAutoStop` (I21)

A flowing espresso or hot-water session always has an `AutoStop`, including after `Unknown`. Steam and flush have no app legs.

### `NoLateStopOnHonestShot` (I22)

No `Weight` or `EstimatedWeight` espresso stop while the true cup weight is over target plus 6 g, on an honest session: the scale healthy, flapping or slow, connected to the core, the DE1 heard throughout, the session seen from its start, and the target unchanged, since the session opened (REVIEW-414 S3). A scale that goes `Stall` or `Silent` for good after the gate keeps the session honest (S5): the estimate must then stop it. On an honest session a `Volume` stop over target plus 6 g with no volume limit set fails too (the backstop fired where the estimate should have), and so does a pour past target plus 6 g with no stop asked for.

### `CoreStartsFlowsOnlyOnAppStart` (I23)

No flow request (an Espresso, Steam, HotWater or HotWaterRinse requested-state write) the core makes on its own (the post-steam purge, the pre-shot flush) unless the start policy is known `AppStart`. A user's own flow request goes out on every machine (#808), as de1app's `start_espresso`, `start_steam`, `start_water` and `start_flush` do (`de1plus/machine.tcl`): a machine that starts flows only from its group head lights the matching button and waits for the press (UL compliance, the firmware's), which the sim models. What the core starts by itself would light a button nobody asked for, and an unread `GhcInfo` may be such a machine (#811, review-739).

### `FlowWriteOnlyWhenQuiet` (I24)

No flow-multiplier (`0x80383C`) write unless the link is up, its state has been heard, that state is Idle or Sleep, and no flow (or maintenance) request the core wrote is still unanswered (#674).

### `ShotWithFlowWriteHasNoCShot` (I25)

A shot that a flow-multiplier write lands in has no `C_shot` (#674).

### `StopTargetMatchesResolvedCup` (I26)

The oracle's own stop target (a dialled yield, else the ratio × the locked dose rounded up, with no cap (X15), else the profile's grams) equals `resolve_cup`'s yield over the same cup (#659).

### `MidShotWeighIsNextShots` (I27)

A dose-scale weigh made while a shot runs never becomes this cup's dose before that shot completes (#664): it is held for the next.

### `DoseSourceIsTheLockedOne` (I28)

A completed shot's dose source is the one its start locked, by the oracle's own record: `scale` only for a weigh no earlier shot started on, else `typed` or `profile` (#664).

### `DoseReadingSpentOnlyByKeptShot` (I29)

A completed shot that started on the cup's dose reading spends it if and only if the core kept the shot (its `ShotCompleted` disposition), while the cup is on that shot's profile (settings-layering §2.4, #664, #773).

### `NeverBlindWithoutAnomaly` (I30)

The converse of #753 step 2's blind rule, so a trigger that fired on every shot couldn't hide behind it: an espresso the realistic model judges (one scale disturbance at most, the DE1 heard throughout, the session seen from its start) with no scale anomaly the core could see is never refused as blind (`scale-lost` or `scale-disturbed`). The oracle over-counts anomalies, so it never flags a shot that had one: a scale delivery gap of `PRE_GATE_GAP` once flowing, a scale op (a load, a mode, a connect, a link change) from 3 s before first flow on, standing in for a preheat settle still moving then.

### `SteamTimeoutWriteOnlyIdle` (I31)

Every packet that changes the steam timeout the DE1 holds, the first one included, is one the core marked idle-only (`De1ShotSettingsWhenIdle`), whoever asked for the change (milk weight, the user's edit, a connect sweep). The world judges it twice. When the core builds an idle-only packet, the last state it heard is `Idle`. When any packet lands on the sim, an ordinary packet never changes the timeout the sim actually holds; the sim's own settings are read at connect first, so the first packet is judged too. The world's lane plays the shell's guard: an idle-only packet that leaves the queue with the DE1 not `Idle` is held, and the core hears it (`shot_settings_write_result`). The core builds no ordinary packet while an idle-only one is unreported (#1095), bar a hot-water pour's, which goes for its dose: before the app's Hot Water request (#1192), or when an idle-only packet is refused in Hot Water with another still queued (#1508). So only a reordered packet or such a pour's may land on a DE1 holding what its builder didn't know; it is exempt, and the landing check waits for the next idle-only packet or read. So the steam time from milk weight is never written mid-steam, and the DE1's own timer is the stop (#847, A12). `Op::MilkSetup` (a milk jug in the library and a calibration on the DE1) and a jug placed on the cup scale with milk in it drive it; the steam-from-milk property and its pins draw them, with sleep and slow writes, and its coverage test counts packets the guard held. Top up 5 s and the calibration sheet's 120 s (#848) are timeouts too, drawn by the same property; −5 s is a stop request, so it writes none.

No eco lift lights steam that is off: I9 (`SteamTempWithinTarget`) holds with a 0 °C target while milk is weighed, and the steam-from-milk pins check it. Nor does a recipe's Steam step (#855): its pins check that arming lifts no eco, that a started run does, and that the user's time and temperature are back on the DE1 after the steam; the property arms, starts, skips and ends a milk drink around everything else it draws.

### Not observable yet

These design invariants need types the public API doesn't expose, so the model doesn't check them: I8 (the effective target equals the desired profile with its overrides, on a mirror too), I12 (no panic; it holds by running at all), I14 (`Honoured` implies the sim isn't flowing), I15 (an owed stop leaves `Owed` only by wind-down or session close), I16 (no espresso volume stop under `Lost` or `Blind`, bar the backstop and `volume_stop_with_scale`), I18 (`last` never pairs a reading with a sample over 1 s old) and I19 (the backstop never fires while the link is `Stale` or `Silent`).

## Known limits

What the scale can't tell apart, so no rule can. The known-failure list (`tests/model/known.rs`) excuses only these, each by its cause and under a ceiling; everything else must hold.

- **A load inside the step band.** A step under `3 g + 12 g/s × dt` is the size a pour makes between readings at the fastest flow the band allows, so a load that small reads as coffee wherever it lands: up to 4.2 g at 10 Hz (inside I13's 6 g), 5.4 g at 5 Hz and 9.5 g at 2 Hz or burst pace (#770, a documented limit). Live touches inside the band are the same.
- **A load that lands while the scale isn't reporting.** With no reading to see it arrive, a load set down in a gap reads as coffee when the scale returns, before or after the gate. Before the gate any gap now makes the shot blind (#753 step 2, X29), so this is left for gaps under the 1 s stale window and for after the gate. The oracle skips I13 for the rest of a session in which a load changed while no readings arrived.
- **A scale back loaded before the gate.** With no `last` there is nothing to check a returning reading against.
- **A step or a bump on a slow scale.** The disturbance check assumes 5 to 10 Hz, so the generators draw neither while a scale is still at a slow pace.
- **A load in the first readings of a slowdown after trust.** The pace takes 5 intervals to judge; a 5 g load in that window ends the shot about 3.4 g early, inside 6 g (REVIEW-762).
- **A change no weighed shot shows yet** (the water leg, #753 step 1). A basket that keeps more water at the same dose, or a flow meter reading high in an unweighed regime, makes the ledger's bound too small; the model draws same-dose shifts up to 10 ml (`LEDGER_SHIFT_MAX_ML`), which stay late.
- **Blind costs** (X29). Any scale anomaly before the gate makes the shot blind; the water leg ends it near the target with a qualifying ledger, or the backstop (`60 + 1.5 × target` ml) without one. These end late, never early: a nudge in preinfusion, a 2 Hz scale that drops one notification, a scale silent at first flow, a Bookoo tare episode.
- **Preheat anomalies** (X30, X31). With auto-tare on, a load or gap in preheat waits for Decenza's settled re-tare (a reading off zero by more than `AT_ZERO_G`, 0.3 g, once it holds still); one still unresolved at first flow makes the shot blind. With auto-tare off the user owns the zero and the settle judges it.
- **The gate opens late on a 1.2 s scale** (REVIEW-553 F1): until it opens a disturbance makes the shot blind. Real scales report at 5 to 10 Hz.
- **Lost reports.** A lost Preinfusion report on a low-pressure pour, and a lost Idle between two hot-water pours, hide a boundary the states would show; both fail toward an early stop and are excused only where removing the lost reports clears the failure.
- **Water lost start reports hide** (#897). When an espresso's first reports are lost, the flow estimate and the water leg add the water of the run proven under pressure (`flow_weight::HiddenPour`). The pour's 0 bar start can't be told from FinalHeating's 0 bar flow by its samples, so that water stays uncounted, and the stop lands late by it: about 7 g past the stop with every report heard in the model's lost-Preinfusion shapes. With the Pouring report lost as well, no session opens before a later report, and the machine's own end stops the shot. Both are late, never early.
