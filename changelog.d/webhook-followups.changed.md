- **Clearer webhook prompt after a restore** — on web, the prompt now names
  only what the backup would change, as on Android: a new address with its
  host, the switch turning on or off, and which events would send (#896). A
  webhook URL saved with a non-English host name is rewritten to its `xn--`
  form, so it keeps sending. Android offers the webhook from a web backup
  made before webhooks were shared, and asks first, like web.
