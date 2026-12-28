//! The codec and the refusal rules: what a hub accepts and the exact words it
//! refuses with (the Android shell's MachineCommandCodecTest cases, and the
//! texts its users see).

use de1_domain::CupChanges;
use de1_relay_app::{
    BrewDoseSet, Decoded, QcField, RecipeStepAction, RecipeTap, RelayCommand as C, ShotStepSet,
    SteamStepSet, Wire, decode_command, encode_command, refusal,
};

fn ok(method: &str, args: &str) -> C {
    match decode_command(method, args) {
        Decoded::Valid(cmd) => cmd,
        Decoded::Invalid(why) => panic!("{method}({args:?}) refused: {why}"),
    }
}

fn refused(method: &str, args: &str) -> String {
    match decode_command(method, args) {
        Decoded::Invalid(why) => why,
        Decoded::Valid(cmd) => panic!("{method}({args:?}) accepted as {cmd:?}"),
    }
}

fn w(method: &str, args: &str) -> Option<Wire> {
    Some(Wire {
        method: method.into(),
        args: args.into(),
    })
}

fn s(t: &str) -> Option<String> {
    Some(t.to_owned())
}

#[test]
fn machine_states() {
    assert_eq!(
        ok("machineState", "STEAM,12"),
        C::StartSteam { tapped_ms: 12 }
    );
    assert_eq!(
        ok("machineState", "HOT_WATER,0"),
        C::StartHotWater { tapped_ms: 0 }
    );
    assert_eq!(ok("machineState", "IDLE"), C::Stop);
    assert_eq!(ok("machineState", "SLEEP"), C::Sleep);
    assert_eq!(ok("machineState", "STEAM_RINSE"), C::StartSteamRinse);
    // A Wake is its own verb, never Stop's, both ways (#1301).
    assert_eq!(encode_command(&C::Stop), w("machineState", "IDLE"));
    assert_eq!(encode_command(&C::Wake), w("wake", ""));
    assert_eq!(ok("wake", ""), C::Wake);
    assert_eq!(
        encode_command(&C::StartShot { tapped_ms: 7 }),
        w("startShot", "7")
    );
    assert_eq!(
        encode_command(&C::StartSteam {
            tapped_ms: u64::MAX
        }),
        w("machineState", &format!("STEAM,{}", u64::MAX))
    );
    // X61: a start says when it was tapped. An older build's, without, is
    // refused with words its user can act on; nothing else takes a time.
    let update = "Update Crema on this device to start the machine from it";
    assert_eq!(refused("machineState", "STEAM"), update);
    assert_eq!(refused("machineState", "HOT_WATER"), update);
    assert_eq!(refused("startShot", ""), update);
    for bad in [
        "",
        "espresso",
        "ESPRESSO",
        "ESPRESSO,1",
        "SCHEDULED_IDLE",
        "REFILL",
        "IDLE,1",
        "WAKE",
        "FLUSH,1",
        "STEAM,",
        "STEAM,-1",
        "STEAM, 1",
        "STEAM,1,2",
        "STEAM,18446744073709551616",
        "HOT_WATER,1x",
    ] {
        refused("machineState", bad);
    }
    assert_eq!(
        refused("machineState", &"X".repeat(40)),
        format!("machine state not relayable: {}", "X".repeat(32))
    );
}

#[test]
fn grind_is_text_and_a_number_is_in_range() {
    for text in [
        "14.5",
        "15",
        "0",
        "2.1.3",
        "4⅓",
        "1 turn + 3",
        "14,5",
        "1e3",
        "NaN",
        "Infinity",
    ] {
        assert_eq!(
            ok("setQcGrind", text),
            C::SetGrind { grind: text.into() },
            "{text}"
        );
    }
    assert_eq!(refused("setQcGrind", "-1"), "grind out of range: -1");
    assert_eq!(
        refused("setQcGrind", " 20000 "),
        "grind out of range: 20000"
    );
    assert_eq!(refused("setQcGrind", "  "), "a grind is required");
    assert_eq!(refused("setQcGrind", ""), "a grind is required");
    assert_eq!(refused("setQcGrind", "a\nb"), "malformed grind");
    assert_eq!(refused("setQcGrind", &"x".repeat(33)), "malformed grind");
    ok("setQcGrind", &"x".repeat(32));
    // Padded: accepted (the hub stores it trimmed); a control character anywhere is not.
    ok("setQcGrind", &format!("12{}", " ".repeat(60_000)));
    assert_eq!(
        refused("setQcGrind", &format!("12{}\u{1}", " ".repeat(60_000))),
        "malformed grind"
    );
    assert_eq!(refused("setQcGrind", "\n\u{1F}12\t\r"), "malformed grind");
    for c in (0x202A..=0x202E)
        .chain(0x2066..=0x2069)
        .chain([0x200E, 0x200F, 0xAD, 0xFEFF])
    {
        let c = char::from_u32(c).expect("scalar");
        assert_eq!(
            refused("setQcGrind", &format!("12{c}3")),
            "malformed grind",
            "{c:?}"
        );
    }
    // Kotlin's whitespace: U+001C is trimmed, so nothing is left; U+0085 is a control.
    assert_eq!(refused("setQcGrind", "\u{1C}"), "a grind is required");
    assert_eq!(refused("setQcGrind", "\u{85}"), "malformed grind");
    // A supplementary format character was never a Kotlin `FORMAT` char.
    ok("setQcGrind", "12\u{E0001}");
    // 32 UTF-16 units: 16 emoji fit, 17 don't.
    ok("setQcGrind", &"😀".repeat(16));
    refused("setQcGrind", &"😀".repeat(17));
    assert_eq!(
        refusal(&C::SetGrind {
            grind: "4 1/3".into()
        }),
        None
    );
    assert!(
        refusal(&C::SetGrind {
            grind: "10000,5".into()
        })
        .is_some()
    );
}

#[test]
fn grinder_pick_carries_its_name() {
    let pick = C::SetActiveGrinder {
        id: s("grinder:niche-zero"),
        name: s("Niche Zero"),
    };
    assert_eq!(
        encode_command(&pick),
        w("setActiveGrinder", "grinder:niche-zero\nNiche Zero")
    );
    assert_eq!(
        ok("setActiveGrinder", "grinder:niche-zero\nNiche Zero"),
        pick
    );
    assert_eq!(
        ok("setActiveGrinder", ""),
        C::SetActiveGrinder {
            id: None,
            name: None
        }
    );
    assert_eq!(
        refused("setActiveGrinder", "grinder:niche-zero"),
        "a grinder pick needs its name"
    );
    assert_eq!(
        refused("setActiveGrinder", "grinder:niche-zero\n"),
        "a name is required"
    );
    assert_eq!(
        refused("setActiveGrinder", "grinder:niche-zero\nNiche\nZero"),
        "malformed name"
    );
    assert_eq!(
        refused("setActiveGrinder", "\nNiche Zero"),
        "an id is required"
    );
    assert_eq!(
        refused("setActiveGrinder", "x\n\u{1C}\u{2000}"),
        "a name is required"
    );
}

#[test]
fn quick_save() {
    assert_eq!(
        ok("quickSave", ""),
        C::QuickSave {
            copy_name: None,
            as_new: false,
            to_profile: false,
        }
    );
    assert_eq!(
        ok("quickSave", "profile"),
        C::QuickSave {
            copy_name: None,
            as_new: false,
            to_profile: true,
        }
    );
    assert_eq!(
        ok("quickSave", "copy:Blooming 2"),
        C::QuickSave {
            copy_name: s("Blooming 2"),
            as_new: false,
            to_profile: true,
        }
    );
    assert_eq!(
        ok("quickSave", "recipe:V60 20 g"),
        C::QuickSave {
            copy_name: s("V60 20 g"),
            as_new: false,
            to_profile: false,
        }
    );
    assert_eq!(
        ok("quickSave", "new:Blooming 2"),
        C::QuickSave {
            copy_name: s("Blooming 2"),
            as_new: true,
            to_profile: true,
        }
    );
    assert_eq!(
        refused("quickSave", "x"),
        "quickSave takes nothing, profile, copy:<name>, recipe:<name> or new:<name>"
    );
    assert_eq!(refused("quickSave", "new: "), "a copy needs a name");
    assert_eq!(
        refused("quickSave", &format!("copy:{}", "n".repeat(129))),
        "malformed name"
    );
    assert_eq!(
        refusal(&C::QuickSave {
            copy_name: None,
            as_new: true,
            to_profile: true,
        })
        .as_deref(),
        Some("Save as new needs a name")
    );
}

#[test]
fn cup_change() {
    let cup = |changes: CupChanges| C::AdjustCup { changes };
    // Grams, a ratio, and one value alone: only what changed travels.
    let grams = CupChanges {
        dose: Some(18.0),
        yield_g: Some(36.0),
        brew_temp: Some(93.0),
        preinf: Some(8.0),
        ..CupChanges::default()
    };
    let wire = r#"{"dose":18.0,"yield":36.0,"brewTemp":93.0,"preinf":8.0}"#;
    assert_eq!(ok("adjustCup", wire), cup(grams));
    assert_eq!(encode_command(&cup(grams)), w("adjustCup", wire));
    let ratio = CupChanges {
        ratio: Some(2.5),
        ..CupChanges::default()
    };
    assert_eq!(ok("adjustCup", r#"{"ratio":2.5}"#), cup(ratio));
    assert_eq!(
        encode_command(&cup(ratio)),
        w("adjustCup", r#"{"ratio":2.5}"#)
    );
    let dose_only = CupChanges {
        dose: Some(18.5),
        ..CupChanges::default()
    };
    assert_eq!(ok("adjustCup", r#"{"dose":18.5}"#), cup(dose_only));
    // A field this hub doesn't know is an older or newer remote's: ignored.
    assert_eq!(
        ok("adjustCup", r#"{"dose":18.5,"steamS":30}"#),
        cup(dose_only)
    );
    let shape = "adjustCup needs this cup's changes as JSON";
    for bad in [
        "",
        "18,36,93,8",
        "[]",
        "null",
        r#"{"dose":"18"}"#,
        r#"{"dose":1e999}"#,
    ] {
        assert_eq!(refused("adjustCup", bad), shape, "{bad}");
    }
    assert_eq!(refused("adjustCup", "{}"), "a cup change needs a value");
    assert_eq!(
        refused("adjustCup", r#"{"yield":36,"ratio":2}"#),
        "a yield in grams and as a ratio together"
    );
    let range = "cup change out of range";
    for bad in [
        r#"{"brewTemp":500}"#,
        r#"{"preinf":-1}"#,
        r#"{"dose":4.9}"#,
        r#"{"yield":4.9}"#,
        r#"{"ratio":0.5}"#,
        r#"{"ratio":20.5}"#,
        r#"{"yield":2000.5}"#,
    ] {
        assert_eq!(refused("adjustCup", bad), range, "{bad}");
    }
    // No yield target at all is a choice; a filter's 1:17 and its grams
    // (X15) travel too.
    ok("adjustCup", r#"{"yield":0}"#);
    ok("adjustCup", r#"{"ratio":17}"#);
    ok("adjustCup", r#"{"yield":254.5}"#);
}

#[test]
fn flags_ids_and_no_argument_verbs() {
    assert_eq!(
        ok("setStopOnWeight", "true"),
        C::SetStopOnWeight { on: true }
    );
    assert_eq!(
        encode_command(&C::SetAutoTare { on: false }),
        w("setAutoTare", "false")
    );
    assert_eq!(
        refused("setStopOnWeight", "yes"),
        "setStopOnWeight needs true or false"
    );
    assert_eq!(
        refused("setAutoTare", ""),
        "setAutoTare needs true or false"
    );
    ok("setActiveProfile", "builtin:classic");
    assert_eq!(refused("setActiveProfile", ""), "an id is required");
    assert_eq!(
        refused("setActiveProfile", &"x".repeat(200)),
        "malformed id"
    );
    assert_eq!(refused("setActiveProfile", "a\nb"), "malformed id");
    ok("setActiveRecipe", "recipe:a");
    assert_eq!(refused("setActiveRecipe", ""), "an id is required");
    assert_eq!(refused("setActiveRecipe", &"x".repeat(129)), "malformed id");
    assert_eq!(refused("setActiveRecipe", "a\nb"), "malformed id");
    assert_eq!(ok("setActiveBean", ""), C::SetActiveBean { id: None });
    assert_eq!(refused("setActiveBean", "a\u{0}b"), "malformed id");
    assert_eq!(ok("startShot", "0"), C::StartShot { tapped_ms: 0 });
    for bad in ["x", "-1", " 1", "1.5", "123456789012345678901"] {
        assert_eq!(
            refused("startShot", bad),
            "startShot takes <tapped ms>",
            "{bad:?}"
        );
    }
    for v in ["wake", "cancelMaintenance", "tareScale", "tareDoseScale"] {
        ok(v, "");
        assert_eq!(refused(v, "x"), format!("{v} takes no arguments"));
    }
    // Reset all of this cup, or clear one value (#662: a remote's ↺).
    assert_eq!(ok("resetCup", ""), C::ResetCup { field: None });
    assert_eq!(
        ok("resetCup", "yield"),
        C::ResetCup {
            field: Some(de1_domain::CupField::Yield)
        }
    );
    assert_eq!(
        encode_command(&C::ResetCup {
            field: Some(de1_domain::CupField::BrewTemp)
        }),
        w("resetCup", "brewTemp")
    );
    assert_eq!(
        refused("resetCup", "x"),
        "resetCup takes nothing or a cup value"
    );
}

#[test]
fn unknown_and_retired_methods() {
    // No backward compatibility (#663): the old brew verbs are unknown.
    for m in [
        "handoff",
        "writeMmr",
        "setQcSteamTime",
        "setQcFlushTemp",
        "quickAdjustBrew",
        "resetBrew",
        "Wake",
        "wakeUp",
        "stop",
    ] {
        assert_eq!(refused(m, "30.0"), format!("unknown relayed control: {m}"));
    }
    assert_eq!(
        refused(&"m".repeat(40), ""),
        format!("unknown relayed control: {}", "m".repeat(32))
    );
}

#[test]
fn machine_settings_are_range_checked_and_never_sent() {
    let qc = |field, value| refusal(&C::SetQc { field, value });
    assert_eq!(
        encode_command(&C::SetQc {
            field: QcField::SteamTime,
            value: 30.0
        }),
        None
    );
    assert_eq!(qc(QcField::SteamTemp, 0.0), None);
    assert_eq!(qc(QcField::SteamTemp, 148.0), None);
    assert_eq!(
        qc(QcField::SteamTemp, 120.0).as_deref(),
        Some("steam temperature out of range: 120.0")
    );
    assert_eq!(
        qc(QcField::SteamTime, 121.0).as_deref(),
        Some("steam time out of range: 121.0")
    );
    assert_eq!(
        qc(QcField::HotWaterVolume, 501.0).as_deref(),
        Some("hot-water volume out of range: 501.0")
    );
    assert_eq!(
        qc(QcField::HotWaterTemp, 98.5).as_deref(),
        Some("hot-water temperature out of range: 98.5")
    );
    assert_eq!(
        qc(QcField::FlushTemp, f32::NAN).as_deref(),
        Some("flush temperature out of range: NaN")
    );
    assert_eq!(qc(QcField::SteamFlow, 1.2), None);
}

fn tap(run: &str, step: &str, tapped_ms: u64) -> RecipeTap {
    RecipeTap {
        run: run.into(),
        step: step.into(),
        tapped_ms,
    }
}

#[test]
fn a_recipe_tap_names_its_run_its_step_and_its_time() {
    use RecipeStepAction as A;
    for (word, action) in [
        ("next", A::Next),
        ("skip", A::Skip),
        ("back", A::Back),
        ("redo", A::Redo),
        ("done", A::Done),
        ("start", A::Start),
        ("startMachine", A::StartMachine),
    ] {
        let cmd = C::RecipeStep {
            tap: tap("run:r", "s_a", 42),
            action,
        };
        let args = format!("run:r,s_a,{word},42");
        assert_eq!(ok("recipeStep", &args), cmd);
        assert_eq!(encode_command(&cmd), w("recipeStep", &args));
    }
    assert_eq!(
        ok("endRecipe", "run:r,s_a,42"),
        C::EndRecipe {
            tap: tap("run:r", "s_a", 42)
        }
    );
    // A run id holds no comma; an imported step's id may.
    assert_eq!(
        ok("recipeStep", "run:r,a,next,b,skip,7"),
        C::RecipeStep {
            tap: tap("run:r", "a,next,b", 7),
            action: A::Skip
        }
    );
    assert_eq!(
        refusal(&C::EndRecipe {
            tap: tap("run:r,x", "s_a", 1)
        })
        .as_deref(),
        Some("malformed id")
    );
}

#[test]
fn a_steam_steps_value_travels_in_whole_grams_or_seconds() {
    for (word, set) in [
        ("150g", Some(SteamStepSet::MilkG(150))),
        ("25s", Some(SteamStepSet::SteamS(25))),
        ("reset", None),
    ] {
        let cmd = C::SetSteamStep {
            tap: tap("run:r", "s_a", 42),
            set,
        };
        let args = format!("run:r,s_a,{word},42");
        assert_eq!(ok("setSteamStep", &args), cmd);
        assert_eq!(encode_command(&cmd), w("setSteamStep", &args));
    }
    for bad in [
        "", "150", "g", "s", "1.5g", "-1s", "+1s", "1e2g", "150G", "65536g", "150g,",
    ] {
        assert_eq!(
            refused("setSteamStep", &format!("run:r,s_a,{bad},42")),
            "setSteamStep takes <run>,<step>,<grams>g|<seconds>s|reset,<tapped ms>",
            "{bad:?}"
        );
    }
}

#[test]
fn a_container_pick_names_its_scale() {
    use de1_domain::ScaleRole::{Cup, Dose};
    for (role, name) in [(Cup, "cup"), (Dose, "dose")] {
        for (id, arg) in [(None, ""), (Some("container:a,b"), "container:a,b")] {
            let cmd = C::PickContainer {
                role,
                id: id.map(str::to_owned),
            };
            let args = format!("{name},{arg}");
            assert_eq!(ok("pickContainer", &args), cmd);
            assert_eq!(encode_command(&cmd), w("pickContainer", &args));
        }
    }
    for bad in ["", "cup", "Cup,", "steam,container:a", ",container:a"] {
        assert_eq!(
            refused("pickContainer", bad),
            "pickContainer takes <cup|dose>,<container id or nothing>",
            "{bad:?}"
        );
    }
    assert_eq!(refused("pickContainer", "cup,a\nb"), "malformed id");
}

#[test]
fn a_recipe_tap_with_anything_missing_is_refused() {
    for bad in [
        "",
        "run:r",
        "run:r,s_a",
        "run:r,s_a,next",
        "run:r,s_a,next,",
        "run:r,s_a,next,-1",
        "run:r,s_a,next,+1",
        "run:r,s_a,next,1.5",
        "run:r,s_a,next, 1",
        "run:r,s_a,next,18446744073709551616",
        // A time, but longer than any u64.
        "run:r,s_a,next,000000000000000000042",
        "run:r,s_a,Next,1",
        "run:r,s_a,pause,1",
        "run:r,s_a,end,1",
        "run:r,next,1",
    ] {
        assert_eq!(
            refused("recipeStep", bad),
            "recipeStep takes <run>,<step>,<action>,<tapped ms>",
            "{bad:?}"
        );
    }
    for bad in [
        "",
        "run:r",
        "run:r,1",
        "run:r,s_a,",
        "run:r,s_a,x",
        "run:r,s_a,000000000000000000042",
    ] {
        assert_eq!(
            refused("endRecipe", bad),
            "endRecipe takes <run>,<step>,<tapped ms>",
            "{bad:?}"
        );
    }
    assert_eq!(refused("recipeStep", ",s_a,next,1"), "an id is required");
    assert_eq!(refused("recipeStep", "run:r,,next,1"), "an id is required");
    assert_eq!(refused("endRecipe", "run:r,a\nb,1"), "malformed id");
    assert_eq!(
        refused("endRecipe", &format!("run:r,{},1", "x".repeat(129))),
        "malformed id"
    );
}

#[test]
fn a_brew_dose_travels_in_tenths_with_what_the_water_does() {
    let dose = |tenths_g, keep_water| {
        Some(BrewDoseSet {
            tenths_g,
            keep_water,
        })
    };
    for (word, set) in [
        ("205", dose(205, None)),
        ("200keep", dose(200, Some(true))),
        ("200scale", dose(200, Some(false))),
        ("reset", None),
    ] {
        let cmd = C::SetBrewDose {
            tap: tap("run:r", "s_a", 42),
            set,
        };
        let args = format!("run:r,s_a,{word},42");
        assert_eq!(ok("setBrewDose", &args), cmd);
        assert_eq!(encode_command(&cmd), w("setBrewDose", &args));
    }
    for bad in [
        "", "keep", "20.5", "-1", "+1", "65536", "200Keep", "keep200",
    ] {
        assert_eq!(
            refused("setBrewDose", &format!("run:r,s_a,{bad},42")),
            "setBrewDose takes <run>,<step>,<tenths of a gram>[keep|scale]|reset,<tapped ms>",
            "{bad:?}"
        );
    }
}

#[test]
fn a_shots_change_names_what_it_sets() {
    for (word, set) in [
        ("dose:205", ShotStepSet::Dose(Some(205))),
        ("dose:reset", ShotStepSet::Dose(None)),
        ("yield:400", ShotStepSet::Yield(Some(400))),
        ("yield:reset", ShotStepSet::Yield(None)),
        ("ratio:225", ShotStepSet::Ratio(225)),
        ("keep", ShotStepSet::KeepYield(true)),
        ("scale", ShotStepSet::KeepYield(false)),
        ("reset", ShotStepSet::Reset),
    ] {
        let cmd = C::SetShotStep {
            tap: tap("run:r", "s_a", 42),
            set,
        };
        let args = format!("run:r,s_a,{word},42");
        assert_eq!(ok("setShotStep", &args), cmd);
        assert_eq!(encode_command(&cmd), w("setShotStep", &args));
    }
    for bad in [
        "",
        "reset:",
        "205",
        "dose:",
        "dose:20.5",
        "dose:-1",
        "yield:65536",
        "ratio:reset",
        "Keep",
    ] {
        let why = refused("setShotStep", &format!("run:r,s_a,{bad},42"));
        assert!(
            why.starts_with("setShotStep takes <run>,<step>,dose:"),
            "{bad:?}: {why}"
        );
    }
}
