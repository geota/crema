## What changed

## Tests

## The other layouts

Behaviour change on one shell? Link the other shell's PR, or the row in `docs/capabilities.md` that says why not.

## Pre-review checklist

See [.github/REVIEW_CHECKLIST.md](REVIEW_CHECKLIST.md). For each item, say "probe test" or "doesn't apply, because …":

- [ ] Reset, reconnect and relaunch mid-shot; state across shots; erase, restore and import
- [ ] Clocks (monotonic vs wall) and ordering (sequence numbers, durable writes first, mid-shot locks)
- [ ] Hub and remote (send only what changed, overlay pending edits, mirror never writes)
- [ ] Machine control (writes only when quiet, never an early stop, prior art cited)
- [ ] Numbers and input (finite values, untrusted strings)

## Review

- [ ] Independent review: this changes machine-control, stop, security or data-loss rules
- [ ] Lead review: refactor with an equality proof, display only, or tests and docs
