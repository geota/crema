- **Flow calibration after going back to an older Crema** — if an older
  build couldn't read a profile's last calibration check, it could count the
  shots that check had already used a second time and change the flow
  multiplier again. Those shots are now left out, and the profile's next
  check uses only shots made from then on (#970). Android and web.
