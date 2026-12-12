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
