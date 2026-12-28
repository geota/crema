# Built-in brew recipes

`builtin.json` holds Crema's built-in hand-brew recipes: a JSON array of
`RecipeDoc` (`src/recipe.rs`, `recipes-unified.md` §2), each a hand brew with
hand steps. It is embedded
into the `de1-domain` crate at compile time (`include_str!`) and exposed by
the [`brew_builtin`](../src/brew_builtin.rs) module — the same approach as the
built-in DE1 profiles in [`../profiles`](../profiles/README.md).

Each recipe is a real, published recipe, credited to its author with a link
to the primary source (`credit`, `sourceUrl`). The numbers are the sources'
own. Crema is not affiliated with, or endorsed by, any of these authors or
companies; the credit line is attribution only.

| id | Credit | Source |
| --- | --- | --- |
| `builtin:hoffmann-1-cup-v60` | James Hoffmann — A Better 1 Cup V60 Technique (2022) | <https://www.youtube.com/watch?v=1oB1oDrDkHM> |
| `builtin:hoffmann-ultimate-v60` | James Hoffmann — The Ultimate V60 Technique (2019) | <https://www.youtube.com/watch?v=AI4ynXzkSQo> |
| `builtin:kasuya-4-6` | Tetsu Kasuya — 4:6 Method (2016 World Brewers Cup Champion) | <https://hario.co.uk/blogs/hario-ambassadors/hario-v60-recipe-interview-with-hario-ambassador-tetsu-kasuya> |
| `builtin:hoffmann-ultimate-aeropress` | James Hoffmann — The Ultimate AeroPress Technique (2021) | <https://www.youtube.com/watch?v=j6VlT_jUVPc> |
| `builtin:aeropress-official` | AeroPress Inc. — official brewing instructions | <https://aeropress.com/pages/how-to-use> |
| `builtin:merikanto-wac-2021` | Tuomas Merikanto — 2021 World AeroPress Champion | <https://aeropress.com/pages/wac-recipes> |
| `builtin:hoffmann-ultimate-french-press` | James Hoffmann — The Ultimate French Press Technique (2016) | <https://www.youtube.com/watch?v=st571DYYTR8> |
| `builtin:hoffmann-ultimate-clever` | James Hoffmann — The Ultimate Clever Dripper Technique (2020) | <https://www.youtube.com/watch?v=RpOdennxP24> |
| `builtin:stumptown-chemex` | Stumptown Coffee Roasters — Chemex Brew Guide | <https://www.stumptowncoffee.com/pages/brew-guide-chemex> |
| `builtin:stumptown-kalita-wave` | Stumptown Coffee Roasters — Kalita Wave Brew Guide | <https://www.stumptowncoffee.com/pages/brew-guide-kalita-wave> |
| `builtin:hoffmann-cold-brew` | James Hoffmann — Everything I Learned About Cold Brew Coffee (2025) | <https://www.youtube.com/watch?v=AB0QLjroFss> |
| `builtin:hoffmann-moka` | Adapted from James Hoffmann — The Ultimate Moka Pot Technique (2022) | <https://www.youtube.com/watch?v=BfDLoIvb0w4> |
| `builtin:hario-syphon` | Hario — Syphon Brew Guide | <https://www.hario.co.uk/pages/brew-guides-syphon> |

`templates.json` holds the drinks (`src/recipe_templates.rs`): New recipe's
templates and the library's built-in drinks (`builtin:drink-<slug>`) are the
same data. A slug is part of a stable id: never rename one. A drink with no
`credit` is our own estimate.
`icons.json` holds the recipe icons (`src/recipe_icon.rs`): the drinks' cups,
the brewers and the glyphs, as paths taken from the approved drawing.

## Rules

- Ids are **stable**: shells persist them as per-method default pointers.
  Renaming or removing one needs a migration.
- **Step ids are committed** and never recomputed, so a run's `stepId` still
  resolves after a built-in changes. The file was generated once by
  `migrate_recipe` over the catalogue as it stood
  (`tests/fixtures/recipes/builtin-v0.json`); a new step gets a new id.
- Today's shells still read built-ins as `BrewRecipe`:
  `builtin_brew_recipes()` projects this file (`legacy_brew_recipe`), and a
  test proves the projection equals the old catalogue exactly.
- Swirls, stirs, "break the crust" and "flip" are `stir` steps with the
  action in `label`. Water targets are running totals (`mode: total`) on the
  cup scale and rise; the last pour equals the hand brew's water. The
  `brew_builtin` tests enforce this shape.
- Built-ins are read-only. The shells never persist or back them up; editing
  goes through a copy (`duplicate_recipe`), credited "Adapted from …".
- `createdAt` / `updatedAt` are `0`: the catalogue has no edit history.
