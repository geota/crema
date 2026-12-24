- **Each finished shot over MQTT, on Android too** — Home automation publishes
  a shot as it ends, to `…/shot` and Home Assistant's "Shot" event: yield, dose,
  ratio, time, why it stopped, and the bean and profile names if you include
  them. The web app's now has the bean and the stop reason too. A shot that ends
  while the broker is away isn't sent later. Both apps.
