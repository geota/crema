- **Merge restore keeps deleted shots deleted** — a shot deleted since the
  backup was made no longer comes back on Merge, even when its row is gone:
  the deleted-shots list leaves it out and the report says "N deleted shots
  left out", as Beans import does (#956). Replace still restores everything.
  Android and web.
- **Merge restore never drops a shot that wasn't deleted** — the deleted-shots
  list now records each shot's id, so a shot from the same second as a deleted
  one still comes back. Deletes recorded by earlier versions only match a shot
  at that exact time. If the list can't be read, Merge is refused with a
  message, and Replace still works. Android and web.
