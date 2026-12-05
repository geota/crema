# Pre-review checklist

Run this yourself before asking for review. Each item comes from a must-fix that independent reviewers kept finding. For each item that applies to your change, add a probe test that would fail if you got it wrong, or say in the PR body why the item doesn't apply.

## State across boundaries

- **DE1 reset and reconnect mid-shot.** `CremaCore::reset()` and `de1_link_lost` must keep the user's state (cup, held weighs, Quick Controls) and clear link-only state (pending writes, reads, `state_seen`). Probe a reset while a shot is still pouring.
- **App relaunch mid-shot or during the drip settle.** Persisted state (`cup_json`, ledgers) loads into a fresh core while the machine may still be in Espresso. Make sure nothing applies to the pour that is still running.
- **Across shots.** No estimator, `last`, held target or dose lock carries from one shot into the next. Check this with a DE1 outage over the shot boundary.
- **Erase all, restore and import.** These clear or replace the core's state too, not just the shell's files.

## Time and ordering

- **Monotonic and wall clock.** The core's `now` restarts at each launch, so anything persisted or compared across launches uses wall time. If you need "newest", use a sequence number, never either clock.
- **Ordering.** A later user action beats an older one: a typed dose beats an earlier weigh, and a release must not overwrite a newer value. Writes that must be durable land on disk before the record they guard is removed. For example, save the ledger before deleting the row.
- **Mid-shot changes.** Decide whether the change affects the running shot or only the next one. Dose and target locks are taken at shot start.

## Hub and remote

- **A remote sends only what the user changed,** never values rebuilt from a possibly stale view. A reset sends a clear, never a computed number.
- **A remote shows pending edits on top of the hub's values.** It re-reads when an edit is acknowledged or refused.
- **A mirror never writes to the machine.**

## Machine control

- **Writes go out only when the machine is quiet:** Idle or Sleep, this link's state already heard, no outstanding state request, no flash or upload in progress.
- **Stops:** never early. Late is acceptable but has a cost, so check de1-model's I13 and I13-late. A blind shot uses the late-only volume stop (#753).
- **Device protocol follows prior art:** Decenza and decaid first; de1app only as the legacy fallback. Cite the file and line.

## Numbers and input

- **Products and sums of user or stored values must be finite.** Guard NaN and infinity before serializing; serde writes them as null, and the record then stops parsing.
- **Strings from profiles or imports are untrusted.** Fill placeholders in one pass, and never parse substituted text again.

## Process

- Run tests in the foreground. Don't go idle waiting on a background job.
- Add a changelog fragment, not an edit to `CHANGELOG.md`, once fragments land (#765).
- Rules live in the core, with a conformance vector. The shells stay thin.
