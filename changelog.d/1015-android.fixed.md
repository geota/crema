- **A DE1 that won't sleep doesn't keep Crema running** — when Crema woke
  your DE1 in the background and its idle sleep doesn't take, Crema stops
  waiting for it 15 minutes after the sleep time and tells you the DE1 is
  still awake, instead of extending the wait each time (#1015). Android.
