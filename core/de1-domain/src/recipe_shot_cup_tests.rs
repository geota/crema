//! The numbers of recipe-this-cup.md §2, on an 18 g → 36 g shot.
use super::*;
use crate::brew_layers::{CupInputs, resolve_cup};
use crate::crema_profile::{BrewDefaults, blank_profile};
use crate::cup_end::{CupEvent, RecipeShotSet};
use crate::recipe_rules::{ResolveCup, resolve_steps};
use crate::yield_target::YieldMode;

const RECIPE: &str = "recipe:t";
const STEP: &str = "s_shot0001";

/// The step's own body: `dose` g, to `target`.
fn own(dose: f32, target: YieldTarget) -> CremaProfile {
    let mut p = blank_profile(&BrewDefaults {
        dose_g: dose,
        ..BrewDefaults::default()
    });
    p.id = "profile:a".into();
    match target {
        YieldTarget::Grams(g) => p.yield_out = g,
        YieldTarget::Ratio(r) => {
            p.yield_mode = YieldMode::Ratio;
            p.target_ratio = r;
            p.yield_out = dose * r;
        }
    }
    p
}

struct Cup {
    own: CremaProfile,
    state: CupState,
}

impl Cup {
    fn new(dose: f32, target: YieldTarget) -> Self {
        Self {
            own: own(dose, target),
            state: CupState::default(),
        }
    }

    fn event(&mut self, event: &CupEvent) {
        self.state.apply(event);
        let weigh = self.state.dose_reading;
        settle_recipe_shot(&self.own, &mut self.state, weigh);
    }

    fn put(&mut self, set: RecipeShotSet) {
        self.event(&CupEvent::SetRecipeShot {
            recipe_id: RECIPE.into(),
            step_id: STEP.into(),
            profile_id: self.own.id.clone(),
            set,
            now_ms: 1,
        });
    }

    fn set(&mut self, field: CupField, value: impl Into<Option<f32>>) {
        self.put(RecipeShotSet::Value {
            field,
            value: value.into(),
        });
    }

    fn keep(&mut self, keep: bool) {
        self.put(RecipeShotSet::KeepYield { keep });
    }

    fn weigh(&mut self, g: f32) {
        self.event(&CupEvent::Weigh { g, now_ms: 2 });
    }

    fn resolved(&self) -> ResolvedCup {
        resolve_cup(&CupInputs {
            changes: self.state.changes,
            dose_typed_seq: self.state.dose_typed_seq,
            dose_reading: self.state.dose_reading,
            profile: Some(self.own.clone()),
            defaults: BrewDefaults::default(),
        })
    }

    /// What the shot runs: its dose and yield.
    fn runs(&self) -> (f32, f32) {
        let r = self.resolved();
        (r.dose.value, r.yield_g.value)
    }

    fn view(&self, water: Option<f32>, open: bool) -> RecipeShotView {
        let mut steps = vec![serde_json::json!({
            "id": STEP, "kind": "shot",
            "profile": {"type": "profile", "id": "profile:a", "name": "A"}
        })];
        steps.extend(water.map(|x| {
            serde_json::json!({
                "id": "s_water001", "kind": "water", "amount": {"mode": "timesShot", "value": x}
            })
        }));
        let doc = RecipeDoc::from_value(serde_json::json!({
            "v": 1, "id": RECIPE, "name": "Test", "createdAt": 1, "updatedAt": 1, "steps": steps
        }))
        .unwrap();
        let cup = self.resolved();
        let mut run = ResolveCup::default();
        run.shot_targets.insert(STEP.into(), cup.yield_g.value);
        let weigh = self.state.dose_reading;
        recipe_shot_view(&ShotDoseInput {
            doc: &doc,
            step_id: STEP,
            resolved: &resolve_steps(&doc, &run),
            own: &self.own,
            cup: &cup,
            shot: self.state.recipe_shot.as_ref(),
            weighed: shot_cup_weighed(&self.state, weigh),
            weighed_g: weigh
                .map(|r| r.g)
                .filter(|_| self.state.changes.dose.is_some()),
            poured_g: None,
            open,
            units: &ViewUnits::default(),
        })
    }

    /// The line, and its button.
    fn says(&self) -> (Option<String>, Option<String>) {
        let v = self.view(None, true);
        (v.line, v.yield_action.map(|a| a.label))
    }
}

fn words(line: &str, button: &str) -> (Option<String>, Option<String>) {
    (Some(line.to_owned()), Some(button.to_owned()))
}

const GRAMS: YieldTarget = YieldTarget::Grams(36.0);
const RATIO: YieldTarget = YieldTarget::Ratio(2.0);

#[test]
fn a_typed_dose_scales_a_grams_yield_until_it_is_kept() {
    let mut cup = Cup::new(18.0, GRAMS);
    cup.set(CupField::Dose, 20.0);
    assert_eq!(cup.runs(), (20.0, 40.0));
    let follows = words("Yield follows: 40 g \u{b7} 1:2", "Keep 36 g");
    assert_eq!(cup.says(), follows);

    cup.keep(true);
    assert_eq!(cup.runs(), (20.0, 36.0));
    assert_eq!(cup.says(), words("Yield stays 36 g", "Scale to 40 g"));
    // It sticks while the dose changes again, past the recipe's own too.
    cup.set(CupField::Dose, 19.0);
    assert_eq!(cup.runs(), (19.0, 36.0));
    assert_eq!(cup.says(), words("Yield stays 36 g", "Scale to 38 g"));
    cup.set(CupField::Dose, 18.0);
    assert_eq!(cup.says(), (None, None));
    assert!(cup.state.changes.is_empty());
    cup.set(CupField::Dose, 17.0);
    assert_eq!(cup.runs(), (17.0, 36.0));

    cup.keep(false);
    assert_eq!(cup.runs(), (17.0, 34.0));
    // ↺ on the dose ends the choice with it.
    cup.set(CupField::Dose, None);
    assert_eq!(cup.runs(), (18.0, 36.0));
    assert_eq!(cup.state.recipe_shot, None);
}

/// The ratio is always the recipe's own, never one worked out of a rounded or
/// scaled number: a hundred steps away and back are where they began.
#[test]
fn the_ratio_never_drifts() {
    let mut cup = Cup::new(17.3, YieldTarget::Grams(38.9));
    for i in 0..100_u8 {
        cup.set(CupField::Dose, 14.0 + f32::from(i) / 10.0);
        let (dose, out) = cup.runs();
        // A ratio's grams are rounded up to the tenth, never below it.
        let more = out - dose * 38.9 / 17.3;
        assert!((-0.001..0.101).contains(&more), "{dose} {out}");
    }
    cup.set(CupField::Dose, 17.3);
    assert_eq!(cup.runs(), (17.3, 38.9));
    assert!(cup.state.changes.is_empty());
}

#[test]
fn a_ratio_recipe_follows_the_dose_and_can_keep_its_grams() {
    let mut cup = Cup::new(18.0, RATIO);
    cup.set(CupField::Dose, 20.0);
    assert_eq!(cup.runs(), (20.0, 40.0));
    assert_eq!(cup.state.changes.yield_target(), None, "it isn't changed");
    cup.keep(true);
    assert_eq!(cup.runs(), (20.0, 36.0));
    assert_eq!(cup.says(), words("Yield stays 36 g", "Scale to 40 g"));
    cup.keep(false);
    cup.weigh(17.0);
    assert_eq!(cup.runs(), (17.0, 34.0));
}

#[test]
fn a_yield_the_person_set_wins_over_the_dose() {
    let mut cup = Cup::new(18.0, GRAMS);
    cup.set(CupField::Yield, 46.0);
    cup.set(CupField::Dose, 20.0);
    assert_eq!(cup.runs(), (20.0, 46.0));
    assert_eq!(
        cup.says(),
        words("Yield 46 g \u{b7} 1:2.3", "Scale to 40 g")
    );
    // The recipe's own grams, set by hand, are kept.
    cup.set(CupField::Yield, 36.0);
    assert_eq!(cup.runs(), (20.0, 36.0));
    cup.set(CupField::Dose, 21.0);
    assert_eq!(cup.runs(), (21.0, 36.0));
    // A ratio set by hand follows the dose as ratios do.
    cup.set(CupField::Ratio, 2.5);
    assert_eq!(cup.runs(), (21.0, 52.5));
    // ↺ on the yield: the dose scales it again.
    cup.set(CupField::Yield, None);
    assert_eq!(cup.runs(), (21.0, 42.0));
}

#[test]
fn a_weighed_dose_goes_by_the_recipes_own_mode() {
    let mut cup = Cup::new(18.0, GRAMS);
    cup.weigh(20.0);
    assert_eq!(cup.runs(), (20.0, 36.0));
    let stays = words("Weighed \u{b7} Yield stays 36 g", "Scale to 40 g");
    assert_eq!(cup.says(), stays);
    cup.keep(false);
    assert_eq!(cup.runs(), (20.0, 40.0));
    let v = cup.view(None, true);
    assert_eq!((v.from, v.back_label), (CupDoseFrom::Scale, None));
    // A new weigh replaces the choice.
    cup.weigh(19.0);
    assert_eq!(cup.runs(), (19.0, 36.0));

    // And a typed dose with its Keep.
    cup.set(CupField::Dose, 21.0);
    assert_eq!(cup.runs(), (21.0, 42.0));
    let back = cup.view(None, true).back_label;
    assert_eq!(back.as_deref(), Some("Back to 19 g weighed"));
    cup.keep(true);
    cup.weigh(17.5);
    assert_eq!(cup.runs(), (17.5, 36.0));
    assert_eq!(cup.state.changes, CupChanges::default());
}

#[test]
fn with_nothing_to_go_by_the_yield_stays() {
    for (dose, out) in [(0.0, 36.0), (18.0, 0.0)] {
        let mut cup = Cup::new(dose, YieldTarget::Grams(out));
        cup.set(CupField::Dose, 20.0);
        assert_eq!(cup.state.changes.yield_target(), None, "{dose} {out}");
        assert_eq!(cup.view(None, true).yield_action, None, "{dose} {out}");
    }
}

#[test]
fn save_leaves_out_what_the_scale_gave() {
    let mut cup = Cup::new(18.0, GRAMS);
    cup.weigh(20.0);
    cup.keep(false);
    cup.set(CupField::BrewTemp, 95.0);
    let saved = |cup: &Cup| {
        shot_to_save(
            &cup.state,
            shot_cup_weighed(&cup.state, cup.state.dose_reading),
        )
    };
    let temp = CupChanges {
        brew_temp: Some(95.0),
        ..CupChanges::default()
    };
    assert_eq!(saved(&cup), temp);
    cup.set(CupField::Yield, 42.0);
    let with_yield = CupChanges {
        yield_g: Some(42.0),
        ..temp
    };
    assert_eq!(saved(&cup), with_yield);
    cup.set(CupField::Dose, 21.0);
    let typed = CupChanges {
        dose: Some(21.0),
        ..with_yield
    };
    assert_eq!(saved(&cup), typed);
}

#[test]
fn the_card_says_the_water_and_its_limit() {
    let mut cup = Cup::new(18.0, GRAMS);
    let water = |cup: &Cup| cup.view(Some(3.0), true).water.unwrap();
    assert_eq!(water(&cup).line, "Hot water 108 g \u{b7} 144 g in the cup");
    cup.set(CupField::Dose, 20.0);
    assert_eq!(water(&cup).line, "Hot water 120 g \u{b7} 160 g in the cup");
    assert_eq!(water(&cup).limit, None);
    cup.set(CupField::Yield, 90.0);
    let v = water(&cup);
    assert_eq!(v.line, "Hot water 250 g \u{b7} 340 g in the cup");
    let limit = "3 \u{d7} the shot is 270 g \u{b7} limited to 250 g";
    assert_eq!(v.limit.as_deref(), Some(limit));
}

#[test]
fn a_started_shot_says_what_it_runs_and_offers_nothing() {
    let mut cup = Cup::new(18.0, GRAMS);
    assert_eq!(cup.view(None, false).locked_line, None);
    cup.set(CupField::Dose, 20.0);
    let v = cup.view(None, true);
    assert_eq!(v.result, "\u{2192} 40 g 1:2");
    assert_eq!(v.back_label.as_deref(), Some("Back to 18 g"));
    assert_eq!(v.dose_label, "Change shot dose, 20 grams");
    let v = cup.view(None, false);
    let line = "20 g \u{2192} 40 g for this cup";
    assert_eq!(v.locked_line.as_deref(), Some(line));
    assert_eq!((v.line, v.yield_action, v.back_label), (None, None, None));
}

#[test]
fn another_picks_changes_end_with_one_undo() {
    // A profile's changes, when a recipe with one Shot is picked.
    let mut state = CupState::default();
    state.apply(&CupEvent::SetValue {
        field: CupField::Yield,
        value: Some(50.0),
        profile_id: Some("profile:a".into()),
        maintenance: false,
        now_ms: 1,
    });
    let plain = state.clone();
    let to = |to_shot| CupEvent::RecipeShotLeft {
        to_shot,
        brew_left: false,
    };
    assert!(state.apply(&to(false)).is_none(), "a hand brew leaves them");
    assert!(state.apply(&to(true)).is_some());
    assert!(state.changes.is_empty());
    state.apply(&CupEvent::Undo);
    assert_eq!(state.changes, plain.changes);
    assert_eq!(state.recipe_shot, None);

    // A recipe's, for whatever is picked next. No profile takes them.
    let mut cup = Cup::new(18.0, GRAMS);
    cup.set(CupField::Dose, 20.0);
    let was = cup.state.clone();
    assert!(!was.applies_to(Some("profile:a")));
    let picked = CupEvent::ProfilePicked {
        profile_id: Some("profile:b".into()),
        maintenance: false,
    };
    assert!(cup.state.apply(&picked).is_none());
    assert!(cup.state.apply(&to(false)).is_some());
    assert!(cup.state.changes.is_empty());
    cup.state.apply(&CupEvent::Undo);
    assert_eq!(cup.state.changes, was.changes);
    assert!(cup.state.is_for_step(RECIPE, STEP));
}

#[test]
fn done_ends_the_cup_and_its_choice() {
    let mut cup = Cup::new(18.0, GRAMS);
    cup.set(CupField::Dose, 20.0);
    cup.keep(true);
    cup.set(CupField::Dose, 18.0);
    assert!(cup.state.recipe_shot.is_some(), "the choice alone");
    cup.state.apply(&CupEvent::RecipeEnded {
        at_end: cup.state.changes,
        reading_seq: None,
    });
    assert_eq!(cup.state.recipe_shot, None);
}

#[test]
fn a_value_out_of_range_is_refused_in_words() {
    let why = |field, v| shot_dose_error(field, v);
    assert_eq!(why(CupField::Dose, 20.0), None);
    assert!(
        why(CupField::Dose, 500.0)
            .unwrap()
            .starts_with("The dose can be ")
    );
    assert!(
        why(CupField::Yield, 0.0)
            .unwrap()
            .starts_with("The yield can be ")
    );
    for field in [
        CupField::Dose,
        CupField::Yield,
        CupField::Ratio,
        CupField::BrewTemp,
    ] {
        assert!(why(field, f32::NAN).is_some(), "{field:?}");
        assert!(why(field, f32::INFINITY).is_some(), "{field:?}");
    }
}
