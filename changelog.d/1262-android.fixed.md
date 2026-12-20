- **Replace restores a history with recipe shots** — on Android, once a
  shot had been pulled on the recipe boot, a Replace stopped half way and
  said storage might be full, after bags, recipes and profiles were already
  replaced. It now restores those shots as the backup has them, notes
  included. A shot that really can't be restored stops the restore before it
  changes anything, and says why (#1262). Android.
- **Merge keeps a run's own row** — when a Merge brought a newer copy of a
  recipe run, the run's own row here could be removed without the backup's
  copy taking its place. Now the backup's copy comes back (#1262). Android.
