use super::*;
use crate::recipe_edit::recipe_edits;
use crate::recipe_validate::RecipeFacts;
use serde_json::{Value, json};

fn step(kind: &str, mode: &str, g: f32) -> Value {
    json!({"id": format!("s_{kind}{mode}{g}"), "kind": kind, "advance": "manual",
           "durationS": 30, "target": {"mode": mode, "g": g, "on": "cupScale"}})
}

fn doc(dose_g: f32, water: Value, steps: Vec<Value>) -> RecipeDoc {
    RecipeDoc::from_value(json!({
        "v": 1, "id": "recipe:t", "name": "Test", "createdAt": 1, "updatedAt": 1,
        "brew": {"method": "pourover", "doseG": dose_g, "water": water}, "steps": steps
    }))
    .unwrap()
}

fn grams(g: f32) -> Value {
    json!({"mode": "grams", "value": g})
}

fn ratio(r: f32) -> Value {
    json!({"mode": "ratio", "value": r})
}

fn v60(water: Value) -> RecipeDoc {
    let steps = [("bloom", 50.0), ("pour", 150.0), ("pour", 250.0)];
    let steps = steps.map(|(kind, g)| step(kind, "total", g));
    doc(15.0, water, steps.to_vec())
}

fn typed(g: f32, keep_water: bool) -> ResolveCup {
    ResolveCup {
        dose_g: Some(g),
        dose_from: CupDoseFrom::Typed,
        keep_water,
        ..ResolveCup::default()
    }
}

/// The water shown and each step's grams.
fn pours(doc: &RecipeDoc, cup: &ResolveCup) -> (f32, Vec<f32>) {
    let r = resolve_steps(doc, cup);
    let g = r.steps.iter().filter_map(|s| s.target.map(|t| t.g));
    (r.brew.unwrap().water_g, g.collect())
}

fn view(doc: &RecipeDoc, cup: &ResolveCup, open: bool) -> BrewDoseView {
    let units = ViewUnits::default();
    brew_dose_view(doc, &resolve_steps(doc, cup), cup, open, &units).unwrap()
}

/// The owner's numbers (#1215): 15 to 20 g on a 250 g recipe.
#[test]
fn a_typed_dose_scales_every_pour_of_a_grams_recipe() {
    let doc = v60(grams(250.0));
    let scaled = pours(&doc, &typed(20.0, false));
    assert_eq!(scaled, (333.0, vec![67.0, 200.0, 333.0]));
    let kept = pours(&doc, &typed(20.0, true));
    assert_eq!(kept, (250.0, vec![50.0, 150.0, 250.0]));
    let weighed = ResolveCup {
        dose_from: CupDoseFrom::Scale,
        ..typed(20.0, false)
    };
    assert_eq!(pours(&doc, &weighed), kept);
}

#[test]
fn a_kept_ratio_recipe_pours_its_own_water() {
    let doc = v60(ratio(16.7));
    // 15 × 16.7 is 250.5, its pours end at 250 g, and 20 × 16.7 is 334.
    let scaled = pours(&doc, &typed(20.0, false));
    assert_eq!(scaled, (334.0, vec![67.0, 200.0, 334.0]));
    let (_, kept) = pours(&doc, &typed(20.0, true));
    assert_eq!(kept, [50.0, 150.0, 250.0]);
}

/// Every dose, every built-in: the last total is the water shown, and no
/// total goes back.
#[test]
fn the_pours_add_up_to_the_water_shown() {
    let builtins = crate::builtin_recipe_docs();
    assert!(builtins.len() > 10);
    let odd = doc(
        17.0,
        grams(255.0),
        vec![
            step("bloom", "add", 33.0),
            step("pour", "add", 111.0),
            step("pour", "add", 111.0),
        ],
    );
    for doc in builtins.iter().chain([&odd]) {
        for tenths in (10_u16..=2_000).step_by(7) {
            let dose = f32::from(tenths) / 10.0;
            let r = resolve_steps(doc, &typed(dose, false));
            let water = r.brew.unwrap().water_g;
            let mut total = 0.0;
            let mut any = false;
            for t in r.steps.iter().filter_map(|s| s.target) {
                any = true;
                match t.mode {
                    crate::TargetMode::Total => {
                        assert!(t.g >= total, "{} at {dose} g", doc.name);
                        total = t.g;
                    }
                    crate::TargetMode::Add => total += t.g,
                }
            }
            assert!(
                !any || total == water,
                "{} at {dose} g: {total} of {water}",
                doc.name
            );
        }
    }
}

/// Ice doesn't follow the coffee, whether or not the totals count it.
#[test]
fn ice_and_times_stay() {
    let iced = |last: f32| {
        doc(
            15.0,
            grams(150.0),
            vec![
                step("add", "add", 100.0),
                step("bloom", "total", last - 100.0),
                step("pour", "total", last),
            ],
        )
    };
    let cup = typed(30.0, false);
    assert_eq!(
        pours(&iced(250.0), &cup),
        (300.0, vec![100.0, 200.0, 400.0])
    );
    assert_eq!(
        pours(&iced(150.0), &cup),
        (300.0, vec![100.0, 100.0, 300.0])
    );
    let r = resolve_steps(&iced(150.0), &cup);
    assert!(r.steps.iter().all(|s| s.duration_s == Some(30)));
}

#[test]
fn the_card_says_what_the_water_does_and_what_goes_back() {
    let doc = v60(grams(250.0));
    let v = view(&doc, &ResolveCup::default(), true);
    assert_eq!(
        (v.label.as_str(), v.g, v.from),
        ("Dose", 15.0, CupDoseFrom::Recipe)
    );
    assert_eq!((v.line, v.water_action, v.back_label), (None, None, None));

    let v = view(&doc, &typed(20.0, false), true);
    assert_eq!(
        v.line.as_deref(),
        Some("Water follows: 333 g \u{b7} 1:16.7")
    );
    let action = v.water_action.unwrap();
    assert_eq!(
        (action.label.as_str(), action.keep_water),
        ("Keep 250 g", true)
    );
    assert_eq!(v.back_label.as_deref(), Some("Back to 15 g"));

    let cup = ResolveCup {
        weighed_g: Some(16.2),
        ..typed(20.0, true)
    };
    let v = view(&doc, &cup, true);
    assert_eq!(v.line.as_deref(), Some("Water stays 250 g \u{b7} 1:12.5"));
    let action = v.water_action.unwrap();
    assert_eq!(
        (action.label.as_str(), action.keep_water),
        ("Scale to 333 g", false)
    );
    assert_eq!(v.back_label.as_deref(), Some("Back to 16.2 g weighed"));

    let v = view(&doc, &cup, false);
    assert_eq!((v.water_action, v.back_label), (None, None));
    assert_eq!(
        v.locked_line.as_deref(),
        Some("Coffee 20 g \u{b7} typed for this cup")
    );

    let weighed = ResolveCup {
        dose_from: CupDoseFrom::Scale,
        ..typed(16.2, false)
    };
    let v = view(&doc, &weighed, true);
    assert_eq!(v.line.as_deref(), Some("Water stays 250 g \u{b7} 1:15.4"));
    assert_eq!((v.water_action, v.back_label), (None, None));
}

/// Saved, the recipe makes the cup the typed dose made: scaled or kept.
#[test]
fn the_edits_make_the_recipe_the_cup_it_was() {
    for water in [grams(250.0), ratio(16.7)] {
        for keep in [false, true] {
            for dose in [12.3, 18.0, 20.0] {
                let doc = v60(water.clone());
                let this = pours(&doc, &typed(dose, keep));
                let ops = brew_dose_edits(&doc, dose, keep);
                let facts = RecipeFacts::default();
                let edit = recipe_edits(doc, ops, &facts, &ViewUnits::default());
                assert_eq!(edit.refused, None);
                let brew = edit.doc.brew.as_ref().unwrap();
                assert_eq!(brew.dose_g, dose);
                let next = pours(&edit.doc, &ResolveCup::default());
                assert_eq!(next, this, "{water} at {dose} g, kept: {keep}");
            }
        }
    }
}

/// A finished run keeps its brew, not the cup: resolved again it is the same,
/// with the water kept too.
#[test]
fn a_finished_brew_resolves_to_what_it_poured() {
    for water in [grams(250.0), ratio(16.7)] {
        for cup in [typed(20.0, false), typed(20.0, true), typed(15.0, false)] {
            let doc = v60(water.clone());
            let ran = resolve_steps(&doc, &cup);
            let again = ResolveCup::of_brew(ran.brew.as_ref().unwrap());
            assert_eq!(resolve_steps(&doc, &again), ran);
        }
    }
}

#[test]
fn a_dose_out_of_range_is_refused() {
    assert_eq!(typed_brew_dose(16.24), Some(16.2));
    for g in [0.0, 0.9, 200.1, f32::NAN, f32::INFINITY] {
        assert_eq!(typed_brew_dose(g), None, "{g}");
    }
}
