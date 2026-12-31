- **A descale stopped at the DE1 no longer counts as finished** — Crema's log
  said a descale had finished even when it was stopped early at the group
  head. A descale always takes the same time, so one that ends well short of
  it now reads as cancelled. When the connection drops during a descale, or
  Crema connects near its end, the log says it ended, not that it finished.
