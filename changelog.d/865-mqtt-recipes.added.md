- **Pick a recipe from Home Assistant** — with MQTT on and commands allowed,
  Home Assistant gets a menu of your pinned recipes that use the DE1. Picking
  one gets it ready on Brew, as on a paired phone, and nothing pours until you
  start it: the card says "Armed over MQTT", with an Undo. New sensors show
  the recipe and its step, and an event says when one finished, ended early or
  was refused, for your automations. Plain MQTT: `recipe/set` (#865). Android
  and web.
