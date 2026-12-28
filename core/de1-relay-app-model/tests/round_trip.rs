//! Property tests for the relayed-command codec.

use de1_relay_app::{
    BrewDoseSet, Decoded, QcField, RecipeStepAction, RecipeTap, RelayCommand as C, ShotStepSet,
    SteamStepSet, decode_command, encode_command, jvm, refusal,
};
use proptest::prelude::*;

/// Text with the characters the rules care about: ASCII, separators the
/// wire uses (`\n`, `,`, `:`), Kotlin-only whitespace, controls, format
/// characters and astral ones.
fn text() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop_oneof![
            8 => prop::char::range('a', 'z'),
            2 => Just(' '),
            1 => prop::sample::select(vec![
                '\n', ',', ':', '\u{1C}', '\u{85}', '\u{A0}', '\u{200E}', '\u{202E}', '\u{FEFF}',
                '⅓', 'é', '😀', '\u{E0001}', '0', '9', '.',
            ]),
            1 => any::<char>(),
        ],
        0..40,
    )
    .prop_map(|cs| cs.into_iter().collect())
}

fn opt_text() -> impl Strategy<Value = Option<String>> {
    prop::option::of(text())
}

/// A brew-override number: mostly in or near the physical ranges, sometimes
/// any double at all.
fn number() -> impl Strategy<Value = f64> {
    prop_oneof![
        4 => 0.0..120.0_f64,
        1 => any::<f64>(),
        1 => Just(0.0),
        1 => Just(-0.0),
    ]
}

fn qc_field() -> impl Strategy<Value = QcField> {
    prop::sample::select(vec![
        QcField::SteamTime,
        QcField::SteamFlow,
        QcField::SteamTemp,
        QcField::HotWaterTemp,
        QcField::HotWaterVolume,
        QcField::FlushTime,
        QcField::FlushTemp,
    ])
}

fn recipe_tap() -> impl Strategy<Value = RecipeTap> {
    (text(), text(), any::<u64>()).prop_map(|(run, step, tapped_ms)| RecipeTap {
        run,
        step,
        tapped_ms,
    })
}

fn recipe_step_action() -> impl Strategy<Value = RecipeStepAction> {
    prop::sample::select(vec![
        RecipeStepAction::Next,
        RecipeStepAction::Skip,
        RecipeStepAction::Back,
        RecipeStepAction::Redo,
        RecipeStepAction::Done,
        RecipeStepAction::Start,
        RecipeStepAction::StartMachine,
    ])
}

fn command() -> impl Strategy<Value = C> {
    prop_oneof![
        any::<u64>().prop_map(|tapped_ms| C::StartShot { tapped_ms }),
        any::<u64>().prop_map(|tapped_ms| C::StartSteam { tapped_ms }),
        any::<u64>().prop_map(|tapped_ms| C::StartHotWater { tapped_ms }),
        prop::sample::select(vec![
            C::Stop,
            C::Wake,
            C::Sleep,
            C::StartFlush,
            C::StartSteamRinse,
            C::StartDescale,
            C::StartClean,
            C::CancelMaintenance,
            C::TareScale,
            C::TareDoseScale,
            C::ResetCup { field: None },
        ]),
        text().prop_map(|id| C::SetActiveProfile { id }),
        (recipe_tap(), recipe_step_action())
            .prop_map(|(tap, action)| C::RecipeStep { tap, action }),
        recipe_tap().prop_map(|tap| C::EndRecipe { tap }),
        (
            recipe_tap(),
            prop::option::of(prop_oneof![
                any::<u16>().prop_map(SteamStepSet::MilkG),
                any::<u16>().prop_map(SteamStepSet::SteamS),
            ])
        )
            .prop_map(|(tap, set)| C::SetSteamStep { tap, set }),
        (
            recipe_tap(),
            prop::option::of((any::<u16>(), any::<Option<bool>>()))
        )
            .prop_map(|(tap, set)| C::SetBrewDose {
                tap,
                set: set.map(|(tenths_g, keep_water)| BrewDoseSet {
                    tenths_g,
                    keep_water
                }),
            }),
        (
            recipe_tap(),
            prop_oneof![
                any::<Option<u16>>().prop_map(ShotStepSet::Dose),
                any::<Option<u16>>().prop_map(ShotStepSet::Yield),
                any::<u16>().prop_map(ShotStepSet::Ratio),
                any::<bool>().prop_map(ShotStepSet::KeepYield),
                Just(ShotStepSet::Reset),
            ]
        )
            .prop_map(|(tap, set)| C::SetShotStep { tap, set }),
        opt_text().prop_map(|id| C::SetActiveBean { id }),
        (any::<bool>(), opt_text()).prop_map(|(dose, id)| C::PickContainer {
            role: if dose {
                de1_domain::ScaleRole::Dose
            } else {
                de1_domain::ScaleRole::Cup
            },
            id,
        }),
        (opt_text(), opt_text()).prop_map(|(id, name)| C::SetActiveGrinder { id, name }),
        any::<bool>().prop_map(|on| C::SetStopOnWeight { on }),
        any::<bool>().prop_map(|on| C::SetAutoTare { on }),
        (qc_field(), any::<f32>()).prop_map(|(field, value)| C::SetQc { field, value }),
        text().prop_map(|grind| C::SetGrind { grind }),
        (
            prop::option::of(number()),
            prop::option::of(number()),
            prop::option::of(number()),
            prop::option::of(number()),
            prop::option::of(number()),
        )
            .prop_map(|(dose, yield_g, ratio, brew_temp, preinf)| C::AdjustCup {
                changes: de1_domain::CupChanges {
                    dose: dose.map(|v: f64| v as f32),
                    yield_g: yield_g.map(|v: f64| v as f32),
                    ratio: ratio.map(|v: f64| v as f32),
                    brew_temp: brew_temp.map(|v: f64| v as f32),
                    preinf: preinf.map(|v: f64| v as f32),
                },
            }),
        prop::sample::select(vec![
            de1_domain::CupField::Dose,
            de1_domain::CupField::Yield,
            de1_domain::CupField::Ratio,
            de1_domain::CupField::BrewTemp,
            de1_domain::CupField::Preinf,
        ])
        .prop_map(|f| C::ResetCup { field: Some(f) }),
        (opt_text(), any::<bool>(), any::<bool>()).prop_map(|(copy_name, as_new, to)| {
            C::QuickSave {
                to_profile: copy_name.is_some() && (as_new || to),
                copy_name,
                as_new,
            }
        }),
    ]
}

proptest! {
    /// A command a sender may build (no refusal) and send (a wire form)
    /// decodes back to itself, except that "no grinder" sends no name
    /// whatever it holds.
    #[test]
    fn sendable_commands_round_trip(cmd in command()) {
        if refusal(&cmd).is_none() && let Some(wire) = encode_command(&cmd) {
            let back = decode_command(&wire.method, &wire.args);
            let expected = match &cmd {
                C::SetActiveGrinder { id: None, .. } => C::SetActiveGrinder { id: None, name: None },
                other => other.clone(),
            };
            prop_assert_eq!(back, Decoded::Valid(expected), "{:?} via {:?}", cmd, wire);
        }
    }

    /// Anything decodes without a panic; what's accepted passes the
    /// refusal rules and re-encodes to a form that decodes the same way.
    #[test]
    fn any_control_decodes(method in prop_oneof![
        3 => prop::sample::select(de1_relay_app::METHODS.to_vec()).prop_map(str::to_owned),
        1 => text(),
    ], args in text()) {
        if let Decoded::Valid(cmd) = decode_command(&method, &args) {
            prop_assert_eq!(refusal(&cmd), None);
            let wire = encode_command(&cmd).expect("an accepted command has a wire form");
            prop_assert_eq!(decode_command(&wire.method, &wire.args), Decoded::Valid(cmd));
        }
    }

    /// Java's Double.toString text parses back to the same double.
    #[test]
    fn doubles_print_and_parse_back(bits in any::<u64>()) {
        let v = f64::from_bits(bits);
        let back = jvm::parse_double(&jvm::double_to_string(v)).expect("parses");
        if v.is_nan() {
            prop_assert!(back.is_nan());
        } else {
            prop_assert_eq!(back.to_bits(), v.to_bits());
        }
    }

    /// Floats print with their own shortest digits, which parse back to them.
    #[test]
    fn floats_print_and_parse_back(bits in any::<u32>()) {
        let v = f32::from_bits(bits);
        let text = jvm::float_to_string(v);
        let back: f32 = jvm::parse_double(&text).expect("parses") as f32;
        if v.is_nan() {
            prop_assert!(back.is_nan());
        } else {
            prop_assert_eq!(back.to_bits(), v.to_bits(), "{}", text);
        }
    }
}
