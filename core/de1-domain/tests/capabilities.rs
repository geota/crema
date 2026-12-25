//! `docs/capabilities.md` (#601): what one layout has and another doesn't.
//! It is written from the gaps in `core/conformance/actions/` and the
//! registry's platform-forced settings, so this test fails when it is stale.
//! The shells' own tests hold the action files to what each layout shows.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;

use de1_domain::settings_registry::{Exposure, SETTINGS};
use serde::Deserialize;
use serde_json::Value;

const LAYOUTS: [(&str, &str); 4] = [
    ("webWide", "Web, wide"),
    ("webPhone", "Web, phone"),
    ("androidWide", "Android tablet"),
    ("androidPhone", "Android phone"),
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Screen {
    title: String,
    actions: Vec<Action>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Action {
    id: String,
    shown: BTreeMap<String, Value>,
    #[serde(default)]
    gaps: BTreeMap<String, String>,
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn screens() -> BTreeMap<String, Screen> {
    let screens: BTreeMap<String, Screen> = fs::read_dir(root().join("core/conformance/actions"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .map(|p| {
            let name = p.file_stem().unwrap().to_str().unwrap().to_owned();
            let screen = serde_json::from_str(&fs::read_to_string(&p).unwrap());
            (
                name.clone(),
                screen.unwrap_or_else(|e| panic!("{name}.json: {e}")),
            )
        })
        .collect();
    assert!(!screens.is_empty());
    screens
}

#[test]
fn every_action_is_shown_or_a_gap_on_each_layout() {
    for (name, screen) in screens() {
        let mut ids: Vec<&str> = screen.actions.iter().map(|a| a.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), screen.actions.len(), "{name}.json repeats an id");
        for a in &screen.actions {
            let at = format!("{name}.json, {}", a.id);
            assert!(!a.shown.is_empty(), "{at}: no layout shows it");
            assert_eq!(
                a.shown.len() + a.gaps.len(),
                LAYOUTS.len(),
                "{at}: a layout twice, or one too many"
            );
            for (layout, _) in LAYOUTS {
                let named = match a.shown.get(layout) {
                    Some(Value::String(label)) => !label.is_empty(),
                    Some(Value::Array(labels)) => {
                        !labels.is_empty() && labels.iter().all(Value::is_string)
                    }
                    Some(_) => false,
                    None => a.gaps.get(layout).is_some_and(|why| !why.trim().is_empty()),
                };
                assert!(
                    named,
                    "{at}: {layout} needs its label, or a gap with the reason"
                );
            }
        }
    }
}

fn capabilities() -> String {
    let mut out = String::from(
        "# Capabilities by layout\n\n\
         What one layout has and another doesn't. Generated: change the files in \
         `core/conformance/actions/` or the settings registry, then run \
         `UPDATE_CAPABILITIES=1 cargo test -p de1-domain --test capabilities` in `core/`.\n\n\
         “Missing” marks a gap nobody has decided on; any other reason is where the \
         action is instead, or why it isn't there.\n\n## Actions\n\n",
    );
    let heads = LAYOUTS.map(|(_, name)| name).join(" | ");
    writeln!(
        out,
        "| Screen | Action | {heads} |\n| --- | --- | --- | --- | --- | --- |"
    )
    .unwrap();
    for screen in screens().values() {
        for a in screen.actions.iter().filter(|a| !a.gaps.is_empty()) {
            let cells = LAYOUTS.map(|(l, _)| a.gaps.get(l).map_or("Yes", String::as_str));
            let action = a.id.replace('-', " ");
            writeln!(
                out,
                "| {} | {action} | {} |",
                screen.title,
                cells.join(" | ")
            )
            .unwrap();
        }
    }
    out.push_str(
        "\n## Settings a platform rules out\n\n| Setting | Platform | Why |\n| --- | --- | --- |\n",
    );
    for s in SETTINGS {
        for (platform, exposure) in [("Web", s.web), ("Android", s.android)] {
            if let Exposure::PlatformForced(why) = exposure {
                writeln!(out, "| `{}` | {platform} | {why} |", s.key).unwrap();
            }
        }
    }
    out
}

#[test]
fn the_capabilities_page_is_current() {
    let path = root().join("docs/capabilities.md");
    let want = capabilities();
    if std::env::var_os("UPDATE_CAPABILITIES").is_some() {
        fs::write(&path, &want).unwrap();
    }
    let got = fs::read_to_string(&path).unwrap_or_default();
    assert!(
        got == want,
        "docs/capabilities.md is stale: run UPDATE_CAPABILITIES=1 cargo test -p de1-domain --test capabilities"
    );
}
