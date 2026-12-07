- **Bean archive fixes** (#704): a Beanconqueror photo is named by what it is
  (`.png`, `.heic`, …) instead of always `.jpg`; web archives and backups
  store photos instead of compressing them again; on Android, a Crema library
  file whose name lost its extension still imports, a shared file is no
  longer removed while the receiving app may still be reading it, a photo set
  on a bag during an import is never overwritten by it, and an archive is read
  the way the web reads it (an entry the import doesn't need is never
  unpacked). Android and web.
