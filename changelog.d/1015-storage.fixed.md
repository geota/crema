- **A tab no longer saves over data it can't read** — when another tab had
  saved something this tab couldn't read, this tab's next save replaced it
  for good. The unreadable data is now kept aside first. While there's no room
  to keep it, or a different copy is already kept, the save waits and the
  banner says so (#1015). Web.
- **Stop-at-weight learning and flow calibration save again without a
  reload** — once damaged data that a full browser storage had kept in place
  could be set aside, saves stayed off until the page was reloaded (#1015).
  Web.
- **A bean archive with too many entries says files and folders** — the limit
  counts both, but the message only said files (#1015). Android and web.
