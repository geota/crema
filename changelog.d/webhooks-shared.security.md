- **Webhook settings are shared, and a restore asks before using them** —
  the webhook switch, URL and events are now shared settings that travel in
  a backup on both web and Android (#661). Restoring a backup never applies
  its webhook settings on its own: Crema shows the host the URL sends to and
  applies them only if you say yes. Declining keeps this device's settings.
  A URL with a hidden character, user info or a non-ASCII host is never
  offered. Web and Android check URLs with the same rule.
