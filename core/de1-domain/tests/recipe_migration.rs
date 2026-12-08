//! Property tests for the guided-brew migration and the recipe document's
//! passthrough (`recipes-unified.md` §2.9, §8). `cargo deny` bans a
//! property-testing crate here, so a small seeded generator drives them, as
//! in `pull_run` and `flow_calibration`; every failure prints its seed.
//!
//! - Every old `BrewRecipe`, as either shell writes it, migrates with every
//!   number, string, timestamp and unknown key unchanged; the projection
//!   back to `BrewRecipe` gives the original; loading again changes nothing.
//! - Any new-shape recipe with unknown keys at any depth saves value-equal.
//! - Any JSON at all, as a recipe or a step, is kept, never dropped.

use de1_domain::{
    BrewRecipe, LEGACY_FIELDS_KEY, RecipeDoc, RecipeEntry, RecipeStep, json_value_eq,
    legacy_brew_recipe, migrated_step_id, recipe_store_load_json,
};
use serde_json::{Map, Value, json};

/// SplitMix64: a tiny deterministic generator.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn chance(&mut self, pct: u64) -> bool {
        self.below(100) < pct
    }
    fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        let i = usize::try_from(self.below(xs.len() as u64)).unwrap();
        &xs[i]
    }
}

const CASES: u64 = 3000;

/// A gram value as a shell stores it: one decimal at most, as a JSON
/// integer (the web) or a float (Android).
fn grams(r: &mut Rng, max: u64) -> Value {
    let tenths = r.below(max * 10);
    let text = if tenths.is_multiple_of(10) && r.chance(50) {
        format!("{}", tenths / 10)
    } else {
        format!("{}.{}", tenths / 10, tenths % 10)
    };
    serde_json::from_str(&text).unwrap()
}

fn text(r: &mut Rng) -> String {
    (*r.pick(&[
        "",
        " ",
        "Swirl",
        "Stir once clockwise — then wait",
        "2× dose",
        "Rinse 🌊",
        "a\"b\\c",
    ]))
    .to_owned()
}

/// An optional field the way the shells write one: absent, `null`, or set.
fn opt(r: &mut Rng, map: &mut Map<String, Value>, key: &str, v: impl FnOnce(&mut Rng) -> Value) {
    match r.below(3) {
        0 => {}
        1 => {
            map.insert(key.into(), Value::Null);
        }
        _ => {
            let x = v(r);
            map.insert(key.into(), x);
        }
    }
}

/// A random JSON value, nested up to `depth`.
fn any_json(r: &mut Rng, depth: u32) -> Value {
    match r.below(if depth == 0 { 4 } else { 6 }) {
        0 => Value::Null,
        1 => json!(r.chance(50)),
        2 => grams(r, 1000),
        3 => json!(text(r)),
        4 => Value::Array((0..r.below(3)).map(|_| any_json(r, depth - 1)).collect()),
        _ => {
            let mut m = Map::new();
            for _ in 0..r.below(4) {
                let k = (*r.pick(&["x", "future", "kind", "id", "v", "g", "mode", "label", "z9"]))
                    .to_owned();
                m.insert(k, any_json(r, depth - 1));
            }
            Value::Object(m)
        }
    }
}

/// Unknown keys a newer build (or a shell) might have put on an old object,
/// some named like a field the new shape writes.
fn old_extras(r: &mut Rng, map: &mut Map<String, Value>, names: &[&str]) {
    for _ in 0..r.below(3) {
        let k = (*r.pick(names)).to_owned();
        if !map.contains_key(&k) {
            map.insert(k, any_json(r, 2));
        }
    }
}

const OLD_STEP_KINDS: &[&str] = &[
    "bloom", "pour", "wait", "steep", "stir", "press", "drawdown", "other",
];

fn old_step(r: &mut Rng, extras: bool) -> Value {
    let mut m = Map::new();
    if r.chance(95) {
        m.insert("kind".into(), json!(r.pick(OLD_STEP_KINDS)));
    }
    opt(r, &mut m, "label", |r| json!(text(r)));
    opt(r, &mut m, "targetWaterG", |r| grams(r, 1000));
    opt(r, &mut m, "durationS", |r| {
        if r.chance(20) {
            // The web editor's number field takes a fraction (#930).
            json!(f64::from(u32::try_from(r.below(9000)).unwrap()) / 10.0)
        } else {
            json!(r.below(900))
        }
    });
    if r.chance(80) {
        m.insert("advance".into(), json!(r.pick(&["auto", "manual"])));
    }
    if extras {
        old_extras(
            r,
            &mut m,
            &["note", "target", "body", "id", "group", "legacyFields", "x"],
        );
    }
    Value::Object(m)
}

fn old_recipe(r: &mut Rng, extras: bool) -> Value {
    let mut m = Map::new();
    m.insert("id".into(), json!(format!("recipe:{:016x}", r.next())));
    m.insert("name".into(), json!(text(r)));
    m.insert(
        "method".into(),
        json!(r.pick(&[
            "pourover",
            "aeropress",
            "french_press",
            "custom:0193a1b2-0000-7000-8000-0000000000c1",
            "My ORB"
        ])),
    );
    m.insert("doseG".into(), grams(r, 100));
    m.insert("waterG".into(), grams(r, 1000));
    opt(r, &mut m, "tempC", |r| grams(r, 100));
    match r.below(4) {
        0 => {}
        1 => {
            m.insert("steps".into(), json!([]));
        }
        _ => {
            let n = r.below(14);
            m.insert(
                "steps".into(),
                Value::Array((0..n).map(|_| old_step(r, extras)).collect()),
            );
        }
    }
    opt(r, &mut m, "notes", |r| json!(text(r)));
    if r.chance(70) {
        m.insert("favourite".into(), json!(r.chance(30)));
    }
    let created = 1_700_000_000_000 + i64::try_from(r.below(1 << 30)).unwrap();
    m.insert("createdAt".into(), json!(created));
    m.insert(
        "updatedAt".into(),
        json!(created + i64::try_from(r.below(1000)).unwrap()),
    );
    opt(r, &mut m, "deletedAt", |r| {
        json!(1_790_000_000_000_i64 + i64::try_from(r.below(1000)).unwrap())
    });
    opt(r, &mut m, "credit", |r| json!(text(r)));
    opt(r, &mut m, "sourceUrl", |_| json!("https://example.com/v60"));
    if extras {
        old_extras(
            r,
            &mut m,
            &[
                "kind",
                "brew",
                "steps2",
                "pinRank",
                "usually",
                "legacyFields",
                "photo",
            ],
        );
    }
    Value::Object(m)
}

fn load(input: &Value) -> Value {
    serde_json::from_str(&recipe_store_load_json(&input.to_string()).unwrap()).unwrap()
}

/// `a` and `b` equal as numbers (JSON integers and floats alike), or both absent/null.
fn same_num(a: Option<&Value>, b: Option<&Value>) -> bool {
    let n = |v: Option<&Value>| v.filter(|v| !v.is_null()).cloned().unwrap_or(Value::Null);
    json_value_eq(&n(a), &n(b))
}

fn same_text(a: Option<&Value>, b: Option<&Value>) -> bool {
    let n = |v: Option<&Value>| v.filter(|v| !v.is_null()).cloned().unwrap_or(Value::Null);
    n(a) == n(b)
}

/// Every old key the migration doesn't read is in `extra`, or under
/// `legacyFields` when the new shape writes that name itself (`new_keys`).
fn extras_kept(old: &Map<String, Value>, new: &Value, read: &[&str], new_keys: &[&str]) -> bool {
    old.iter()
        .filter(|(k, _)| !read.contains(&k.as_str()))
        .all(|(k, v)| {
            if new_keys.contains(&k.as_str()) || k == LEGACY_FIELDS_KEY {
                new[LEGACY_FIELDS_KEY]
                    .get(k)
                    .is_some_and(|w| json_value_eq(v, w))
            } else {
                new.get(k).is_some_and(|w| json_value_eq(v, w))
            }
        })
}

/// The keys a migrated hand step writes.
const STEP_KEYS: &[&str] = &[
    "id",
    "group",
    "label",
    "prep",
    "requires",
    "kind",
    "body",
    "target",
    "contents",
    "durationS",
    "advance",
    "vesselId",
];

#[test]
fn every_old_guided_brew_migrates_with_nothing_lost() {
    const READ: &[&str] = &[
        "id",
        "name",
        "method",
        "doseG",
        "waterG",
        "tempC",
        "steps",
        "notes",
        "favourite",
        "createdAt",
        "updatedAt",
        "deletedAt",
        "credit",
        "sourceUrl",
    ];
    const STEP_READ: &[&str] = &["kind", "label", "targetWaterG", "durationS", "advance"];
    for seed in 0..CASES {
        let mut r = Rng(seed);
        let extras = r.chance(50);
        let old = old_recipe(&mut r, extras);
        let o = old.as_object().unwrap();
        let out = load(&json!({"oldRecipes": [old.clone()], "now": 1}));
        let doc = &out["library"][0];
        assert_eq!(doc["v"], 1, "seed {seed}: kept opaque: {old}");
        let ctx = format!("seed {seed}\n  old {old}\n  new {doc}");
        assert!(same_text(o.get("id"), doc.get("id")), "{ctx}");
        assert!(same_text(o.get("name"), doc.get("name")), "{ctx}");
        assert!(
            same_text(o.get("method"), doc["brew"].get("method")),
            "{ctx}"
        );
        assert!(same_num(o.get("doseG"), doc["brew"].get("doseG")), "{ctx}");
        assert!(
            same_num(o.get("waterG"), doc["brew"]["water"].get("value")),
            "{ctx}"
        );
        assert_eq!(doc["brew"]["water"]["mode"], "grams", "{ctx}");
        assert!(same_num(o.get("tempC"), doc["brew"].get("tempC")), "{ctx}");
        for k in ["notes", "credit", "sourceUrl"] {
            assert!(same_text(o.get(k), doc.get(k)), "{k}: {ctx}");
        }
        for k in ["createdAt", "updatedAt", "deletedAt"] {
            assert!(same_num(o.get(k), doc.get(k)), "{k}: {ctx}");
        }
        let fav = o.get("favourite") == Some(&json!(true));
        assert_eq!(doc["pinRank"] == json!(0), fav, "{ctx}");
        assert!(
            extras_kept(o, doc, READ, RecipeDoc::KEYS),
            "recipe extras: {ctx}"
        );

        let old_steps = o
            .get("steps")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let steps = doc["steps"].as_array().unwrap();
        if old_steps.is_empty() {
            assert_eq!(steps.len(), 1, "{ctx}");
            assert_eq!(steps[0]["kind"], "pour", "{ctx}");
            assert!(
                same_num(o.get("waterG"), steps[0]["target"].get("g")),
                "{ctx}"
            );
        } else {
            assert_eq!(steps.len(), old_steps.len(), "{ctx}");
        }
        for (i, (os, ns)) in old_steps.iter().zip(steps).enumerate() {
            let os = os.as_object().unwrap();
            assert_eq!(
                ns["id"],
                json!(migrated_step_id(o["id"].as_str().unwrap(), i)),
                "{ctx}"
            );
            let kind = os.get("kind").and_then(Value::as_str).unwrap_or("pour");
            let want = if kind == "other" { "instruction" } else { kind };
            assert_eq!(ns["kind"], want, "step {i}: {ctx}");
            assert!(
                same_text(os.get("label"), ns.get("label")),
                "step {i}: {ctx}"
            );
            match os.get("durationS").and_then(Value::as_f64) {
                Some(d) if d.fract() != 0.0 => {
                    // Rounded to whole seconds; the value as stored is kept.
                    assert!(
                        json_value_eq(&ns["durationS"], &json!(d.round())),
                        "step {i}: {ctx}"
                    );
                    assert!(
                        json_value_eq(&ns[LEGACY_FIELDS_KEY]["durationS"], &os["durationS"]),
                        "step {i}: {ctx}"
                    );
                }
                _ => assert!(
                    same_num(os.get("durationS"), ns.get("durationS")),
                    "step {i}: {ctx}"
                ),
            }
            let advance = os.get("advance").cloned().unwrap_or(json!("auto"));
            assert_eq!(ns["advance"], advance, "step {i}: {ctx}");
            match os.get("targetWaterG").filter(|v| !v.is_null()) {
                None => assert_eq!(ns["target"], Value::Null, "step {i}: {ctx}"),
                Some(g) => {
                    assert!(json_value_eq(g, &ns["target"]["g"]), "step {i}: {ctx}");
                    assert_eq!(ns["target"]["mode"], "total", "step {i}: {ctx}");
                    assert_eq!(ns["target"]["on"], "cupScale", "step {i}: {ctx}");
                    assert_eq!(ns["contents"], "water", "step {i}: {ctx}");
                }
            }
            assert!(
                extras_kept(os, ns, STEP_READ, STEP_KEYS),
                "step {i} extras: {ctx}"
            );
        }

        // The projection gives the old recipe back, as the core reads it
        // (when it has no keys the old shape didn't define).
        let extras = o.keys().any(|k| !READ.contains(&k.as_str()))
            || old_steps.iter().any(|s| {
                s.as_object()
                    .unwrap()
                    .keys()
                    .any(|k| !STEP_READ.contains(&k.as_str()))
            });
        if let (false, Ok(mut want)) = (extras, serde_json::from_value::<BrewRecipe>(old.clone())) {
            let RecipeEntry::Doc(d) = RecipeEntry::from_value(doc.clone()) else {
                panic!("{ctx}")
            };
            let back = legacy_brew_recipe(&d).unwrap_or_else(|| panic!("no projection: {ctx}"));
            if want.steps.is_empty() {
                want.steps.clone_from(&back.steps); // the explicit pour
            }
            assert_eq!(back, want, "{ctx}");
        }

        // Loading again changes nothing, and is the same on every run.
        let again = load(&json!({"newRecipes": out["library"], "now": 2}));
        assert_eq!(again["writeNew"], false, "{ctx}");
        assert_eq!(again["library"], out["library"], "{ctx}");
        assert_eq!(load(&json!({"oldRecipes": [old], "now": 1})), out, "{ctx}");
    }
}

/// A random machine step as a newer Crema would write it.
fn machine_step(r: &mut Rng, i: u64) -> Value {
    let id = format!("s_m{i:07}");
    match r.below(3) {
        0 => {
            let profile = if r.chance(50) {
                json!({"type": "profile", "id": "p-1", "name": text(r)})
            } else {
                json!({"type": "beanProfile", "fallbackId": "p-2", "fallbackName": text(r)})
            };
            let yt = match r.below(3) {
                0 => Value::Null,
                1 => json!({"mode": "grams", "value": grams(r, 100)}),
                _ => json!({"mode": "ratio", "value": grams(r, 20)}),
            };
            json!({"id": id, "group": "machine", "label": null, "prep": null, "requires": [], "kind": "shot",
                "profile": profile, "doseG": if r.chance(50) { grams(r, 30) } else { Value::Null },
                "yieldTarget": yt, "tempOffsetC": null, "preinfS": if r.chance(30) { grams(r, 20) } else { Value::Null }})
        }
        1 => {
            let amount = if r.chance(50) {
                json!({"mode": "grams", "value": grams(r, 250)})
            } else {
                json!({"mode": "timesShot", "value": grams(r, 5)})
            };
            json!({"id": id, "group": "machine", "label": null, "prep": text(r), "requires": [], "kind": "water",
                "amount": amount, "tempC": null, "vesselId": null})
        }
        _ => {
            json!({"id": id, "group": "machine", "label": "Steam milk", "prep": null, "requires": [], "kind": "steam",
            "milkG": grams(r, 300), "steamS": null, "steamTempC": null,
            "milk": r.pick(&["dairy", "oat", "pistachio"]), "finishC": null,
            "texture": r.pick(&["silky", "smooth", "foamy"]), "vesselId": "container:1"})
        }
    }
}

/// Put an unknown key on `v` and on every object below it whose key isn't
/// one this build writes (no key a known object reads is touched).
fn sprinkle(r: &mut Rng, v: &mut Value, n: &mut u64) {
    match v {
        Value::Object(m) => {
            for (_, child) in m.iter_mut() {
                sprinkle(r, child, n);
            }
            if r.chance(60) {
                *n += 1;
                m.insert(format!("zFuture{n}"), any_json(r, 2));
            }
        }
        Value::Array(items) => {
            for child in items {
                sprinkle(r, child, n);
            }
        }
        _ => {}
    }
}

#[test]
fn any_recipe_with_unknown_keys_at_any_depth_saves_value_equal() {
    for seed in 0..CASES {
        let mut r = Rng(seed ^ 0x5eed);
        let old = old_recipe(&mut r, false);
        let mut doc = load(&json!({"oldRecipes": [old]}))["library"][0].clone();
        let steps = doc["steps"].as_array_mut().unwrap();
        for i in 0..r.below(4) {
            let at = usize::try_from(r.below(steps.len() as u64 + 1)).unwrap();
            steps.insert(at, machine_step(&mut r, i));
        }
        if r.chance(50) {
            doc["usually"] = json!({"coffee": {"coffeeKey": "k", "name": text(&mut r), "roaster": null}, "grinderId": null});
            doc["grinderSettings"] = json!([{"grinderModel": "motto", "settings": {"rpm": 80}}]);
        }
        let mut n = 0;
        sprinkle(&mut r, &mut doc, &mut n);
        let ctx = format!("seed {seed}\n  in {doc}");
        let entry = RecipeEntry::from_value(doc.clone());
        let RecipeEntry::Doc(d) = &entry else {
            panic!("opaque: {ctx}")
        };
        assert!(
            d.steps
                .iter()
                .all(|s| !matches!(s.kind, de1_domain::StepKind::Unknown(_))),
            "an unknown key made a step Unknown: {ctx}"
        );
        let saved: Value = serde_json::from_str(&serde_json::to_string(&entry).unwrap()).unwrap();
        assert!(json_value_eq(&saved, &doc), "{ctx}\n  out {saved}");
    }
}

#[test]
fn any_json_as_a_step_or_a_recipe_is_kept() {
    for seed in 0..CASES {
        let mut r = Rng(seed ^ 0xbad);
        let v = any_json(&mut r, 3);
        // As a step: kept whole (an object without a string id gains one).
        let step = RecipeStep::from_value(v.clone(), "s_fallback");
        let saved: Value = serde_json::from_str(&serde_json::to_string(&step).unwrap()).unwrap();
        let strip = |x: &Value| {
            let mut x = x.clone();
            if let Some(m) = x.as_object_mut() {
                m.remove("id");
            }
            x
        };
        assert!(
            json_value_eq(&strip(&saved), &strip(&v)),
            "seed {seed}: {v} -> {saved}"
        );
        if let Some(id) = v.get("id").and_then(Value::as_str) {
            assert_eq!(saved["id"], id, "seed {seed}");
        }
        // As a library row, new shape or old: never dropped, never a panic.
        let row = match &v {
            Value::Object(m) if r.chance(50) => {
                let mut m = m.clone();
                m.insert("v".into(), json!(1));
                Value::Object(m)
            }
            _ => v.clone(),
        };
        let out = load(&json!({"newRecipes": [row.clone()]}));
        assert_eq!(out["library"].as_array().unwrap().len(), 1, "seed {seed}");
        if let Ok(doc) = RecipeDoc::from_value(row.clone()) {
            let _ = serde_json::to_string(&doc).unwrap();
        } else if row.get("v").is_some() {
            assert_eq!(
                out["library"][0], row,
                "seed {seed}: an opaque row is kept as it is"
            );
        }
    }
}

#[test]
fn a_known_step_without_an_id_settles_in_one_load() {
    // #930: an import or a hand edit drops a step's id. The step reads as
    // its kind on the first load (not as Unknown until the repaired id is
    // written), so the load that writes the id is the only one that writes.
    for seed in 0..200 {
        let mut r = Rng(seed ^ 0x1d);
        let old = old_recipe(&mut r, false);
        let mut doc = load(&json!({"oldRecipes": [old]}))["library"][0].clone();
        let steps = doc["steps"].as_array_mut().unwrap();
        steps.push(machine_step(&mut r, 0));
        for s in steps.iter_mut() {
            let m = s.as_object_mut().unwrap();
            m.remove("id");
            // A stored group isn't trusted, and an import may leave it out:
            // a step read as Unknown would be written back without it.
            m.remove("group");
        }
        let ctx = format!("seed {seed}\n  in {doc}");
        let RecipeEntry::Doc(d) = RecipeEntry::from_value(doc.clone()) else {
            panic!("opaque: {ctx}")
        };
        assert!(
            d.steps
                .iter()
                .all(|s| !matches!(s.kind, de1_domain::StepKind::Unknown(_)) && !s.id.is_empty()),
            "{ctx}"
        );
        let first = load(&json!({"newRecipes": [doc]}));
        assert_eq!(first["writeNew"], true, "{ctx}");
        let again = load(&json!({"newRecipes": first["library"]}));
        assert_eq!(again["writeNew"], false, "{ctx}");
        assert_eq!(again["library"], first["library"], "{ctx}");
    }
}

#[test]
fn a_known_step_without_an_id_settles_in_one_load() {
    // #930: an import or a hand edit drops a step's id. The step reads as
    // its kind on the first load (not as Unknown until the repaired id is
    // written), so the load that writes the id is the only one that writes.
    for seed in 0..200 {
        let mut r = Rng(seed ^ 0x1d);
        let old = old_recipe(&mut r, false);
        let mut doc = load(&json!({"oldRecipes": [old]}))["library"][0].clone();
        let steps = doc["steps"].as_array_mut().unwrap();
        steps.push(machine_step(&mut r, 0));
        for s in steps.iter_mut() {
            let m = s.as_object_mut().unwrap();
            m.remove("id");
            // A stored group isn't trusted, and an import may leave it out:
            // a step read as Unknown would be written back without it.
            m.remove("group");
        }
        let ctx = format!("seed {seed}\n  in {doc}");
        let RecipeEntry::Doc(d) = RecipeEntry::from_value(doc.clone()) else {
            panic!("opaque: {ctx}")
        };
        assert!(
            d.steps
                .iter()
                .all(|s| !matches!(s.kind, de1_domain::StepKind::Unknown(_)) && !s.id.is_empty()),
            "{ctx}"
        );
        let first = load(&json!({"newRecipes": [doc]}));
        assert_eq!(first["writeNew"], true, "{ctx}");
        let again = load(&json!({"newRecipes": first["library"]}));
        assert_eq!(again["writeNew"], false, "{ctx}");
        assert_eq!(again["library"], first["library"], "{ctx}");
    }
}

#[test]
fn old_import_named_extras_remain_legacy_metadata_not_runtime_intent() {
    let legacy = json!({"id":"legacy:example","name":"Example brew","method":"pourover","doseG":15,"waterG":250,"createdAt":1,"updatedAt":1,"steps":[{"kind":"pour","targetWaterG":250,"pourSettings":{"old":"metadata"},"flowMlPerSec":"old value"}]});
    let out = load(&json!({"oldRecipes":[legacy],"now":1}));
    let raw = &out["library"][0];
    assert!(matches!(
        RecipeEntry::from_value(raw.clone()),
        RecipeEntry::Doc(_)
    ));
    let step = &raw["steps"][0];
    assert_eq!(
        step[LEGACY_FIELDS_KEY]["pourSettings"],
        json!({"old":"metadata"})
    );
    assert_eq!(step[LEGACY_FIELDS_KEY]["flowMlPerSec"], "old value");
    let again = load(&json!({"newRecipes":out["library"],"now":2}));
    assert_eq!(again["writeNew"], false);
    assert_eq!(again["library"], out["library"]);
}

#[test]
fn unsupported_typed_and_malformed_ingredients_are_opaque_in_the_store() {
    let raw = json!({"v":1,"id":"recipe:example","name":"Example drink","requires":[],"steps":[{"id":"s_shot","kind":"shot","profile":{"type":"profile","id":"example-profile","name":"Example profile"}},{"id":"s_water","kind":"water","amount":{"mode":"volumeMl","value":120}}],"importSource":{"intact":true}});
    let mut malformed = raw.clone();
    malformed["id"] = json!("recipe:example-2");
    malformed["steps"][1]["amount"]["value"] = json!({"future":120});
    let input = json!([raw, malformed]);
    let out = load(&json!({"newRecipes":input,"now":1}));
    assert_eq!(out["notes"]["opaque"], 2);
    assert_eq!(out["writeNew"], false);
    assert_eq!(out["library"], input);
}
