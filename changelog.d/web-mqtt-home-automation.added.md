- **Home automation over MQTT on the web** — Settings › Sharing › Home
  automation publishes the DE1 to your own MQTT broker on this Wi-Fi while the
  tab is open, over the broker's WebSocket port. Home Assistant finds the DE1
  by itself; openHAB, Node-RED and others read the same topics. Crema can make
  the broker password, which stays in this tab unless you choose Remember.
  Commands from your hub (wake and sleep) are off until you turn them on, and are
  never run while a shot pours. A DE1 your hub woke goes back to sleep after two
  hours unused, even with "Sleep after" set to Never. Web.
