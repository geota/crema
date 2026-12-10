- **Merge restore keeps deleted shots deleted** — a shot deleted since the
  backup was made no longer comes back on Merge, even when its row is gone:
  the deleted-shots list leaves it out and the report says "N deleted shots
  left out", as Beans import does (#956). Replace still restores everything.
  Android and web.
