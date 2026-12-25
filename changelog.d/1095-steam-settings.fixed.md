- **Hot water always pours your dose and steam keeps your time after a lost
  reply** — when the DE1 never confirmed a new steam time, hot water started
  during that steam could put the old time back, or pour the old dose until
  it was next idle (#1095).
- **No steam-time change on a steam started right after waking** — when
  Crema couldn't read the DE1's steam settings on connecting to it asleep, its
  own could arrive just as you started steam. They now wait until the DE1 is
  idle (#1095).
- **Connecting another DE1 starts afresh** — with the first one's link lost
  during a shot, steam or hot water, the next DE1 was taken for the same one:
  two steams could be recorded as one, and a stop meant for the first could
  reach the second (#1095).
