- Undo after a bag's grinder settings puts the old speeds back too when the
  grinder drops off right after changing its preset.
- Saving a grind while the grinder's presets can't be read no longer stores a
  preset that can't be found again, which stopped the bag's speeds from being
  sent too. The speeds are saved, and the bag keeps its preset if it's the one
  selected. If the bag has another preset, its grinder settings stay as they
  were and only the grind is saved.
- Saving a bag in the editor keeps a grinder speed that was changed elsewhere
  while the editor was open.
