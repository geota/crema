//! Which shot is behind the graph, before, during and after a shot.

use std::time::Duration;

use de1_domain::{
    BehindShot, BehindShots, BrewDefaults, CremaProfile, CupChanges, GraphBehind, ShotBean,
    ShotSelections,
};

use crate::{CremaCore, Source};

fn profile(id: &str) -> CremaProfile {
    CremaProfile {
        id: id.to_owned(),
        name: id.to_owned(),
        ..de1_domain::blank_profile(&BrewDefaults::default())
    }
}

fn shot(id: &str) -> BehindShot {
    BehindShot {
        id: id.to_owned(),
        completed_at: 1,
        yield_g: Some(36.0),
        duration_ms: 30_000,
        points: Vec::new(),
    }
}

fn shots(marked: Option<&str>, last: &str) -> BehindShots {
    BehindShots {
        marked: marked.map(shot),
        last: Some(shot(last)),
    }
}

/// Brew on profile `p1` with a bag of Halo.
fn ready() -> CremaCore {
    let mut core = CremaCore::new();
    core.set_desired_profile(Some(&profile("p1")), &CupChanges::default(), Duration::ZERO);
    core.set_shot_selections(bag("Halo"));
    core.on_notification(Source::De1State, &[2, 0], 10);
    core
}

fn bag(name: &str) -> ShotSelections {
    ShotSelections {
        bean: Some(ShotBean {
            bean_id: Some(name.to_lowercase()),
            name: name.to_owned(),
            ..ShotBean::default()
        }),
        profile_id: Some("p1".to_owned()),
        profile_name: Some("p1".to_owned()),
        ..ShotSelections::default()
    }
}

/// What the shell does: look the next pair up and hand its shots in.
fn look_up(core: &mut CremaCore, found: BehindShots) {
    let pair = core.next_shot_pair().expect("a pair");
    core.set_shots_behind(pair, found);
}

fn drawn(core: &CremaCore, setting: GraphBehind, shot_shown: bool) -> Option<&str> {
    core.graph_behind(setting, shot_shown)
        .map(|s| s.id.as_str())
}

#[test]
fn ready_shows_the_next_ones_and_the_default_shows_nothing() {
    let mut core = ready();
    assert_eq!(
        drawn(&core, GraphBehind::Last, false),
        None,
        "not looked up"
    );
    look_up(&mut core, shots(Some("m"), "l"));
    assert_eq!(drawn(&core, GraphBehind::default(), false), None);
    assert_eq!(drawn(&core, GraphBehind::Marked, false), Some("m"));
    assert_eq!(drawn(&core, GraphBehind::Last, false), Some("l"));

    // Another bag or profile: these aren't its shots.
    core.set_shot_selections(bag("Ember"));
    assert_eq!(drawn(&core, GraphBehind::Last, false), None);
    core.set_shot_selections(bag("Halo"));
    assert_eq!(drawn(&core, GraphBehind::Last, false), Some("l"));
    core.set_desired_profile(Some(&profile("p2")), &CupChanges::default(), Duration::ZERO);
    assert_eq!(drawn(&core, GraphBehind::Last, false), None);

    look_up(&mut core, shots(None, "l"));
    assert_eq!(
        drawn(&core, GraphBehind::Marked, false),
        None,
        "none marked"
    );
}

#[test]
fn a_shot_keeps_what_it_started_with_until_the_ready_state() {
    let mut core = ready();
    look_up(&mut core, shots(Some("m"), "l"));
    core.on_notification(Source::De1State, &[4, 5], 100);
    // Everything changes during the shot; the choice still switches at once.
    core.set_shot_selections(bag("Ember"));
    look_up(&mut core, shots(None, "x"));
    for shown in [true, false] {
        assert_eq!(drawn(&core, GraphBehind::Marked, shown), Some("m"));
        assert_eq!(drawn(&core, GraphBehind::Last, shown), Some("l"));
        assert_eq!(drawn(&core, GraphBehind::Off, shown), None);
    }
    core.on_notification(Source::De1State, &[2, 0], 30_000);
    core.on_tick(40_000);
    // Saved, and looked up again: the last shot is the one on screen now.
    core.set_shot_selections(bag("Halo"));
    look_up(&mut core, shots(Some("m"), "just-made"));
    assert_eq!(drawn(&core, GraphBehind::Last, true), Some("l"));
    assert_eq!(drawn(&core, GraphBehind::Last, false), Some("just-made"));
    core.reset();
    assert_eq!(drawn(&core, GraphBehind::Last, true), Some("l"));
}

#[test]
fn a_shot_of_another_coffee_or_profile_starts_with_nothing_behind() {
    let mut core = ready();
    look_up(&mut core, shots(Some("m"), "l"));
    core.set_shot_selections(bag("Ember"));
    core.on_notification(Source::De1State, &[4, 5], 100);
    assert_eq!(drawn(&core, GraphBehind::Last, true), None);
}

/// Brew's whole choice: profile `id`, and a bag of Halo.
fn choose(core: &mut CremaCore, id: &str) -> crate::CoreOutput {
    core.set_shot_selections(ShotSelections {
        profile_id: Some(id.to_owned()),
        profile_name: Some(id.to_owned()),
        ..bag("Halo")
    });
    core.set_desired_profile(Some(&profile(id)), &CupChanges::default(), Duration::ZERO)
}

#[test]
fn a_start_before_the_upload_has_nothing_of_the_profile_that_didnt_run() {
    // The title the DE1 last took says what runs while the core can't.
    for (title, want) in [
        (Some("p1"), None),
        (Some("p2"), Some("l")),
        (None, Some("l")),
    ] {
        let mut core = ready();
        choose(&mut core, "p2");
        core.last_active_profile_title = title.map(str::to_owned);
        assert!(core.profile_sync.held_profile().is_none());
        look_up(&mut core, shots(Some("m"), "l"));
        core.on_notification(Source::De1State, &[4, 5], 100);
        assert_eq!(drawn(&core, GraphBehind::Last, false), want, "{title:?}");
    }
}

#[test]
fn a_pour_over_profile_has_no_shots() {
    let mut core = ready();
    let filter = CremaProfile {
        beverage_type: de1_domain::BeverageType::Pourover,
        ..profile("p1")
    };
    core.set_desired_profile(Some(&filter), &CupChanges::default(), Duration::ZERO);
    assert_eq!(core.next_shot_pair(), None);
}

#[test]
fn a_profile_with_no_id_has_no_shots() {
    let mut core = ready();
    core.set_desired_profile(Some(&profile("")), &CupChanges::default(), Duration::ZERO);
    assert_eq!(core.next_shot_pair(), None);
}

#[test]
fn the_json_bridge_reads_what_the_store_writes() {
    let mut core = ready();
    let pair = serde_json::to_string(&core.next_shot_pair()).unwrap();
    let found = serde_json::to_string(&shots(None, "l")).unwrap();
    core.set_shots_behind_json(&pair, &found).unwrap();
    assert_eq!(drawn(&core, GraphBehind::Last, false), Some("l"));
    assert!(core.set_shots_behind_json("null", &found).is_err());
}

fn change(
    upserted: &[&str],
    deleted: &[&str],
    kinds: de1_history::ChangeKinds,
) -> de1_history::ChangeSet {
    let ids = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect();
    de1_history::ChangeSet {
        seq: 1,
        upserted: ids(upserted),
        deleted: ids(deleted),
        kinds,
    }
}

#[test]
fn a_change_takes_away_only_the_next_shots_ones_it_may_have_made_wrong() {
    use de1_history::ChangeKinds as Kinds;
    let all = Kinds::ALL;
    let marks = Kinds {
        marks: true,
        ..Kinds::default()
    };
    let note = Kinds {
        text: true,
        display: true,
        ..Kinds::default()
    };
    let facet = Kinds {
        facet: true,
        ..Kinds::default()
    };
    let both = (Some("m"), Some("l"));
    for (what, c, want) in [
        ("another shot saved", change(&["new"], &[], all), both),
        ("another deleted", change(&[], &["old"], all), both),
        ("a note on the last", change(&["l"], &[], note), both),
        (
            "a note on the marked one",
            change(&["m"], &[], marks.union(note)),
            both,
        ),
        ("nothing", change(&[], &[], Kinds::default()), both),
        (
            "the mark taken off",
            change(&[], &[], marks),
            (None, Some("l")),
        ),
        (
            "another marked, and pinned with it",
            change(&["new"], &[], marks.union(facet)),
            (None, Some("l")),
        ),
        (
            "the marked one deleted",
            change(&[], &["m"], all.union(marks)),
            (None, Some("l")),
        ),
        (
            "the last deleted",
            change(&[], &["l"], all),
            (Some("m"), None),
        ),
        (
            "the last moved to another bag",
            change(&["l"], &[], facet),
            (Some("m"), None),
        ),
        ("the bags", change(&[], &[], facet), (None, None)),
    ] {
        let mut core = ready();
        look_up(&mut core, shots(Some("m"), "l"));
        assert_eq!(core.shots_behind_changed(Some(&c)), want != both, "{what}");
        // The ready graph, and a shot that starts before the next look-up.
        for _ in 0..2 {
            let now = (
                drawn(&core, GraphBehind::Marked, false),
                drawn(&core, GraphBehind::Last, false),
            );
            assert_eq!(now, want, "{what}");
            core.on_notification(Source::De1State, &[4, 5], 100);
        }
    }
}

#[test]
fn a_running_shot_keeps_its_own_when_anything_may_have_changed() {
    let mut core = ready();
    assert!(!core.shots_behind_changed(None));
    look_up(&mut core, shots(Some("m"), "l"));
    core.on_notification(Source::De1State, &[4, 5], 100);
    assert!(core.shots_behind_changed(None));
    assert_eq!(drawn(&core, GraphBehind::Marked, true), Some("m"));
    core.on_notification(Source::De1State, &[2, 0], 30_000);
    core.on_tick(40_000);
    assert_eq!(drawn(&core, GraphBehind::Last, true), Some("l"));
    assert_eq!(drawn(&core, GraphBehind::Last, false), None);
}
