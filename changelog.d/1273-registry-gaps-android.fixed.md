- **Erase all data erases the scheduled wake and crash reports** — it now
  cancels the scheduled wake and its sleep backstop and deletes what they
  kept about the last espresso machine, and deletes saved crash reports
  (#1273). Android.
- **A backup no longer says there's nothing to back up when there is** — a
  device whose only data is its maintenance log, Visualizer settings, flow
  calibration or deleted-shots list now backs it up, as web does (#1273).
  Android.
- **A restore checks the flow calibration first** — a restore now refuses
  when the flow calibration couldn't be read, as web does (#1273). Android.
