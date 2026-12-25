# Capabilities by layout

What one layout has and another doesn't. Generated: change the files in `core/conformance/actions/` or the settings registry, then run `UPDATE_CAPABILITIES=1 cargo test -p de1-domain --test capabilities` in `core/`.

“Missing” marks a gap nobody has decided on; any other reason is where the action is instead, or why it isn't there.

## Actions

| Screen | Action | Web, wide | Web, phone | Android tablet | Android phone |
| --- | --- | --- | --- | --- | --- |
| Bag | freeze | In the bag's editor: Frozen storage | In the bag's editor: Frozen storage | Yes | Yes |
| Bag | delete everywhere | Yes | The delete dialog asks | The delete dialog asks | The delete dialog asks |
| Quick Controls | tabs | One panel shows everything | Yes | One panel shows everything | Yes |
| Quick Controls | yield target off | Yes | Yes | Missing: only Stop on weight can be turned off | Missing: only Stop on weight can be turned off |
| Quick Controls | brew temperature | Yes | Yes | Yes | A cell with a title and no switch, so there is nothing to read |
| Quick Controls | flush temperature | Yes | Yes | Yes | Missing: the cell it shares with Pre-inf sets only the time |
| Quick Controls | save to recipe | On Brew's This cup chip: Quick Controls don't open on the web while a recipe is armed | On Brew's This cup chip: Quick Controls don't open on the web while a recipe is armed | Yes | Yes |
| Quick Controls | save to profile instead | Missing: Quick Controls don't open on the web while a recipe is armed | Missing: Quick Controls don't open on the web while a recipe is armed | Yes | Yes |
| Quick Controls | pick favourite | Yes | The phone's sheet has no favourites: Brew's own picker is above it | Yes | The phone's sheet has no favourites: Brew's own picker is above it |
| Quick Controls | search favourites | Yes | The phone's sheet has no favourites: Brew's own picker is above it | It is there, but the field has no label to read | The phone's sheet has no favourites: Brew's own picker is above it |
| Roaster | delete everywhere | Yes | The delete dialog asks | The delete dialog asks | The delete dialog asks |
| Shot | view upload | Missing: a copy with a public page offers only Share link | Missing: a copy with a public page offers only Share link | Yes | Yes |
| Shot | delete everywhere | Yes | Yes | The delete dialog asks | The delete dialog asks |
| Recipe (machine steps) | duplicate | Missing: an own step recipe can't be copied on the web | Missing: an own step recipe can't be copied on the web | Yes | Yes |
| Recipe (machine steps) | delete | In the recipe's editor | In the recipe's editor | Yes | Yes |

## Settings a platform rules out

| Setting | Platform | Why |
| --- | --- | --- |
| `PROXY_ROLE` | Web | a browser tab can't hold the DE1 for other devices |
| `PROXY_HOST` | Web | the web is never a remote |
| `PROXY_PORT` | Web | the web is never a remote |
| `REPLAY_PRIMARY` | Web | the web is never a remote |
