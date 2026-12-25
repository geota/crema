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
