- **Home automation over MQTT on Android** — Settings › Sharing › Home
  automation publishes the DE1 to your own MQTT broker. Crema looks for the
  broker and for Home Assistant on your Wi-Fi, and can make the broker password,
  which stays sealed on this device. It connects in the clear or over TLS: a
  self-signed certificate is used only once you confirm its fingerprint, and a
  changed one asks again. Commands from your hub (wake and sleep) are
  off until you turn them on. Android.
