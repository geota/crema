- **Background wake and sleep follow-ups** — a Bengle that woke itself for
  its scheduled window while Crema was away is now put back to sleep 2 h
  after the window, even with "Sleep after" set to Never, as when Crema sees
  the wake happen. On Android, a background window whose safety alarm fired
  early sets that alarm again. A window started just as the previous one
  ended no longer has its connection closed under it (#1029).
