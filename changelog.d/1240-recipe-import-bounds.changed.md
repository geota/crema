- **A recipe file can't set what the editor wouldn't** — importing a recipe
  keeps its steps, and any profile it brings, inside the ranges the editors
  take: a 121 s steam becomes 120 s, a 110 °C profile step 105 °C. The preview
  lists each change with the old and the new value. A profile you already have
  is found as the file has it and used as it is.
- **The recipe editors take the same ranges on web and Android** — and a value
  sent to the machine stops where the machine's own controls do: a shot's dose
  5–30 g, a Water step 20–250 g or up to 6 × the shot. A saved recipe outside
  them keeps its values, and opening a field without changing it no longer
  changes it. A saved dose above 30 g says "Runs as 30 g", as the shot does.
- **A Water step stops where the machine does** — "× the shot" goes up to
  what reaches 250 g after the shot before it (4.1 × after a 60 g shot), and
  an import fits it the same way. A step past it, after its shot was raised,
  keeps its value and says "Runs as 250 g". An imported temperature offset
  stops where its profile still runs, and the preview says so. On Android, a
  typed minus sign is kept.
