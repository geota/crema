//! The shot behind the graph: an earlier shot of the next one's coffee and
//! profile, drawn faint behind the live lines.
//!
//! Two shots can be there, and the setting [`GraphBehind`] says which: the
//! **shot to match**, which the person marked by hand (a rating never picks
//! one), and the
//! **last shot**. The history store finds both for a [`ShotPair`]
//! (`de1_history::store::Store::shots_behind`), and the core keeps the ones a
//! running shot started with (`de1_app::CremaCore::graph_behind`).
//!
//! A shot can be drawn only when it has a curve and was pulled on a profile
//! with an id: never a pour-over, a hand brew, a run with no shot, or a replay.

use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use typeshare::typeshare;

use crate::shot_capture::profile_id_of_shot;
use crate::{BeverageType, CremaProfile, ShotSelections, TimedSample};

/// How faint the shot behind is drawn, as an opacity: about 1.5:1 against the
/// card in both themes, and the live lines stay above 3:1 over it.
pub const BEHIND_ALPHA: f32 = 0.27;

/// "Behind the graph": what is drawn behind the live lines.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GraphBehind {
    /// Nothing.
    #[default]
    Off,
    /// The shot to match. With none marked, nothing is drawn.
    Marked,
    /// The last shot.
    Last,
}

impl GraphBehind {
    /// The setting after "Use this" on a shot: marking one turns the shot to
    /// match on, and taking the mark off leaves the setting alone.
    #[must_use]
    pub fn after_use(self, marked: bool) -> Self {
        if marked { Self::Marked } else { self }
    }

    /// The setting named `s`; anything else is [`Self::Off`].
    #[must_use]
    pub fn parse(s: &str) -> Self {
        serde_json::from_value(Value::from(s)).unwrap_or_default()
    }
}

/// [`GraphBehind::after_use`] over the settings' names.
#[must_use]
pub fn graph_behind_after_use(setting: &str, marked: bool) -> String {
    match serde_json::to_value(GraphBehind::parse(setting).after_use(marked)) {
        Ok(Value::String(s)) => s,
        _ => String::new(),
    }
}

/// A coffee and a profile: a shot is drawn only behind shots of its own. The
/// bag is named, not resolved: the store knows which bags are one coffee.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotPair {
    /// The profile's library id.
    pub profile_id: String,
    /// The bag's id. No bag at all matches only shots with none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bean_id: Option<String>,
    /// The bag's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bean_name: Option<String>,
    /// The bag's roaster.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roaster_name: Option<String>,
}

impl ShotPair {
    /// The pair of a shot that runs `profile` (`None` when the core holds
    /// none) with `sel` selected. `None` for a pour-over profile, and without
    /// a profile id, which matches nothing.
    #[must_use]
    pub fn of(profile: Option<&CremaProfile>, sel: &ShotSelections) -> Option<Self> {
        if profile.is_some_and(|p| p.beverage_type == BeverageType::Pourover) {
            return None;
        }
        let profile_id = profile_id_of_shot(profile, None, sel)?;
        let bean = sel.bean.as_ref();
        Some(Self {
            profile_id,
            bean_id: bean.and_then(|b| b.bean_id.clone()),
            bean_name: bean.map(|b| b.name.clone()),
            roaster_name: bean.and_then(|b| b.roaster_name.clone()),
        })
    }
}

/// One point of the curve behind the graph.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BehindPoint {
    /// Time since the shot started, ms.
    pub t_ms: u32,
    /// Group pressure, bar.
    pub pressure: f32,
    /// Group flow, ml/s.
    pub flow: f32,
    /// Weight, g. `None` with no scale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<f32>,
}

/// A shot to draw behind the graph, with what its label says.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BehindShot {
    /// The shot.
    pub id: String,
    /// When it completed, Unix epoch ms.
    #[typeshare(serialized_as = "I64")]
    pub completed_at: i64,
    /// Its yield, g.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yield_g: Option<f32>,
    /// Its time, ms.
    pub duration_ms: u32,
    /// Its curve, at most [`BEHIND_POINTS`] points. Empty when the row keeps
    /// its samples elsewhere: the shell reads them and reduces them with
    /// [`behind_curve_json`].
    pub points: Vec<BehindPoint>,
}

/// [`BehindShot::label`]'s input over JSON: what the words depend on besides
/// the shot.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BehindLabelInput {
    /// Now, Unix epoch ms.
    #[typeshare(serialized_as = "I64")]
    pub now_ms: i64,
    /// The device's offset from UTC now, minutes.
    pub tz_offset_min: i32,
    /// Its offset when the shot completed: another one across a clock change.
    pub shot_tz_offset_min: i32,
    /// The weight unit as the settings store it: `"oz"`, else grams.
    pub weight_unit: String,
}

/// The label on the graph: which shot is behind it.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BehindLabel {
    /// On a wide page, after "Behind:": "your shot from yesterday, 36.0 g in
    /// 38 s".
    pub long: String,
    /// On a phone: "Yesterday · 36.0 g · 38 s".
    pub short: String,
}

impl BehindShot {
    /// What the label says of this shot. Its day is the device's, by the
    /// calendar. With no yield it says only the time.
    #[must_use]
    pub fn label(&self, input: &BehindLabelInput) -> BehindLabel {
        const DAY_MS: i64 = 86_400_000;
        let day =
            |ms: i64, offset_min: i32| (ms + i64::from(offset_min) * 60_000).div_euclid(DAY_MS);
        let ago = |n: i64, unit: &str| format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" });
        let today = day(input.now_ms, input.tz_offset_min);
        let when = match today - day(self.completed_at, input.shot_tz_offset_min) {
            ..=0 => "today".to_owned(),
            1 => "yesterday".to_owned(),
            n @ 2..14 => ago(n, "day"),
            n @ 14..60 => ago(n / 7, "week"),
            n @ 60..730 => ago(n / 30, "month"),
            n => ago(n / 365, "year"),
        };
        let time = format!("{} s", self.duration_ms.saturating_add(500) / 1000);
        let weight = self.yield_g.filter(|g| g.is_finite()).map(|g| {
            if input.weight_unit == "oz" {
                format!("{:.2} oz", crate::grams_to_oz(g))
            } else {
                format!("{g:.1} g")
            }
        });
        let mut capital = when.clone();
        capital[..1].make_ascii_uppercase();
        BehindLabel {
            long: match &weight {
                Some(w) => format!("your shot from {when}, {w} in {time}"),
                None => format!("your shot from {when}, {time}"),
            },
            short: [Some(capital), weight, Some(time)]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" \u{b7} "),
        }
    }
}

/// [`BehindShot::label`] over JSON: a `BehindShot` and a [`BehindLabelInput`]
/// in, a [`BehindLabel`] out.
///
/// # Errors
/// When either doesn't parse.
pub fn behind_label_json(shot_json: &str, input_json: &str) -> Result<String, String> {
    let shot: BehindShot = serde_json::from_str(shot_json).map_err(|e| e.to_string())?;
    let input: BehindLabelInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&shot.label(&input)).map_err(|e| e.to_string())
}

/// The two shots that can be behind the graph, for one [`ShotPair`].
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BehindShots {
    /// The shot to match.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marked: Option<BehindShot>,
    /// The last shot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<BehindShot>,
}

impl BehindShots {
    /// The one `setting` draws.
    #[must_use]
    pub fn pick(&self, setting: GraphBehind) -> Option<&BehindShot> {
        match setting {
            GraphBehind::Off => None,
            GraphBehind::Marked => self.marked.as_ref(),
            GraphBehind::Last => self.last.as_ref(),
        }
    }
}

/// The most points a curve behind the graph has, whatever the shot's length.
pub const BEHIND_POINTS: usize = 300;

/// The curve of `samples`: every sample of an ordinary shot, and evenly
/// spaced ones of a longer shot, its first and last among them. Never more
/// than [`BEHIND_POINTS`]. A sample with no finite pressure or flow is left
/// out.
#[must_use]
pub fn behind_curve(samples: &[TimedSample]) -> Vec<BehindPoint> {
    let n = samples.len();
    let take = n.min(BEHIND_POINTS);
    (0..take)
        .map(|i| {
            if take == n {
                i
            } else {
                i * (n - 1) / (take - 1)
            }
        })
        .filter_map(|i| {
            let s = &samples[i];
            let (pressure, flow) = (s.sample.group_pressure, s.sample.group_flow);
            (pressure.is_finite() && flow.is_finite()).then(|| BehindPoint {
                t_ms: u32::try_from(s.elapsed.as_millis()).unwrap_or(u32::MAX),
                pressure,
                flow,
                weight: s.scale_weight.filter(|w| w.is_finite()),
            })
        })
        .collect()
}

/// [`behind_curve`] over JSON: a shot's `record.samples` in, the points out.
///
/// # Errors
/// When the samples don't parse.
pub fn behind_curve_json(samples_json: &str) -> Result<String, String> {
    let samples: Vec<TimedSample> =
        serde_json::from_str(samples_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&behind_curve(&samples)).map_err(|e| e.to_string())
}

/// What [`usable_profile_id`] reads of a row, its samples only counted.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RowFacts {
    profile: Option<Value>,
    profile_id: Option<Value>,
    deleted_at: Option<Value>,
    brew_method: Option<Value>,
    run_only: Option<Value>,
    replay: Option<Value>,
    record: Option<RecordFacts>,
    summary: Option<SummaryFacts>,
}

#[derive(Deserialize)]
struct RecordFacts {
    samples: Option<Vec<IgnoredAny>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SummaryFacts {
    sample_count: Option<f64>,
    pourover: Option<bool>,
}

/// Whether a stored profile is a pour-over's.
fn is_pourover(profile: &Value) -> bool {
    profile
        .get("beverage_type")
        .and_then(Value::as_str)
        .is_some_and(|t| BeverageType::from_alias(t) == BeverageType::Pourover)
}

/// The profile id of a shot that can be behind the graph, from its row as a
/// history stores it; `None` for one that can't. A row the core wrote counts
/// its own samples, and has no summary; a light row has only its summary's
/// count. A pour-over profile is never drawn: the row has its profile, or
/// `profile_json` is it where the history keeps it apart, or the summary says
/// so.
#[must_use]
pub fn usable_profile_id(row_json: &str, profile_json: Option<&str>) -> Option<String> {
    let row: RowFacts = serde_json::from_str(row_json).ok()?;
    let apart = || profile_json.and_then(|p| serde_json::from_str(p).ok());
    let pourover = row
        .profile
        .or_else(apart)
        .map(|p| is_pourover(&p))
        .or(row.summary.as_ref().and_then(|s| s.pourover))
        .unwrap_or(false);
    let yes = |v: &Option<Value>| v.as_ref().and_then(Value::as_bool) == Some(true);
    let inline = row.record.and_then(|r| r.samples).map_or(0, |s| s.len());
    let counted = row.summary.and_then(|s| s.sample_count).unwrap_or(0.0);
    if pourover
        || row.deleted_at.is_some()
        || row.brew_method.is_some()
        || yes(&row.run_only)
        || yes(&row.replay)
        || (inline == 0 && counted <= 0.0)
    {
        return None;
    }
    let id = row.profile_id?.as_str()?.trim().to_owned();
    (!id.is_empty()).then_some(id)
}

/// Whether "Use this" can mark the shot in `row_json` as the shot to match.
#[must_use]
pub fn can_match(row_json: &str) -> bool {
    usable_profile_id(row_json, None).is_some()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::ShotBean;

    fn sample(ms: u64, pressure: f32) -> TimedSample {
        let mut s: TimedSample = serde_json::from_value(json!({
            "elapsed": ms,
            "sample": {
                "sampleTime": 0, "groupPressure": 9.0, "groupFlow": 2.0, "headTemp": 92.0,
                "mixTemp": 90.0, "setMixTemp": 92.0, "setHeadTemp": 92.0,
                "setGroupPressure": 9.0, "setGroupFlow": 0.0, "frameNumber": 1, "steamTemp": 0.0
            },
            "scaleWeight": 1.0
        }))
        .unwrap();
        s.sample.group_pressure = pressure;
        s
    }

    #[test]
    fn a_curve_is_never_longer_than_its_bound_and_keeps_both_ends() {
        for n in [0_u64, 1, 2, 299, 300, 301, 599, 600, 5_000] {
            let samples: Vec<_> = (0..n).map(|i| sample(i * 100, 9.0)).collect();
            let curve = behind_curve(&samples);
            assert_eq!(curve.len(), samples.len().min(BEHIND_POINTS), "{n} samples");
            assert!(curve.windows(2).all(|w| w[0].t_ms < w[1].t_ms), "{n}");
            if n > 0 {
                assert_eq!(curve[0].t_ms, 0);
                assert_eq!(u64::from(curve[curve.len() - 1].t_ms), (n - 1) * 100);
            }
        }
        let mut odd = vec![sample(0, f32::NAN), sample(100, 3.0)];
        odd[1].scale_weight = Some(f32::INFINITY);
        let curve = behind_curve(&odd);
        assert_eq!((curve.len(), curve[0].weight), (1, None));
    }

    #[test]
    fn only_a_shot_with_a_curve_and_a_profile_can_be_behind() {
        let row = |patch: Value| {
            let mut v = json!({"id": "a", "profileId": "p", "record": {"samples": [{}]}});
            for (k, x) in patch.as_object().unwrap() {
                v[k] = x.clone();
            }
            usable_profile_id(&v.to_string(), None)
        };
        assert_eq!(row(json!({})).as_deref(), Some("p"));
        let light = json!({"record": {"samples": []}, "summary": {"sampleCount": 90}});
        assert_eq!(row(light).as_deref(), Some("p"), "a light row's count");
        for no in [
            json!({"profileId": null}),
            json!({"profileId": " "}),
            json!({"deletedAt": 5}),
            json!({"brewMethod": "pourover"}),
            json!({"runOnly": true}),
            json!({"replay": true}),
            json!({"profile": {"beverage_type": "pourover"}}),
            json!({"record": {"samples": []}, "summary": {"sampleCount": 90, "pourover": true}}),
            json!({"record": {"samples": []}}),
            json!({"record": {"samples": []}, "summary": {"sampleCount": 0}}),
        ] {
            assert_eq!(row(no.clone()), None, "{no}");
        }
        let flat = json!({"id": "a", "profileId": "p", "summary": {"sampleCount": 9}}).to_string();
        let apart = |t: &str| json!({ "beverage_type": t }).to_string();
        assert_eq!(usable_profile_id(&flat, Some(&apart("pourover"))), None);
        assert!(usable_profile_id(&flat, Some(&apart("espresso"))).is_some());
        assert!(!can_match("not json"));
    }

    #[test]
    fn use_this_turns_the_shot_to_match_on_and_clearing_leaves_the_setting() {
        for s in ["off", "marked", "last", "", "newer"] {
            assert_eq!(graph_behind_after_use(s, true), "marked", "{s}");
        }
        assert_eq!(graph_behind_after_use("last", false), "last");
        assert_eq!(graph_behind_after_use("marked", false), "marked");
        assert_eq!(graph_behind_after_use("newer", false), "off");
    }

    #[test]
    fn the_label_says_when_by_the_devices_calendar_and_how_it_came_out() {
        const HOUR: i64 = 3_600_000;
        // 1 May 2027, 00:30 UTC.
        let now = 1_809_131_400_000;
        let shot = |ago_h: i64, yield_g: Option<f32>| BehindShot {
            id: "a".into(),
            completed_at: now - ago_h * HOUR,
            yield_g,
            duration_ms: 37_600,
            points: Vec::new(),
        };
        let label = |s: &BehindShot, tz: i32, unit: &str| {
            s.label(&BehindLabelInput {
                now_ms: now,
                tz_offset_min: tz,
                shot_tz_offset_min: tz,
                weight_unit: unit.into(),
            })
        };
        let yesterday = label(&shot(1, Some(36.04)), 0, "g");
        assert_eq!(yesterday.long, "your shot from yesterday, 36.0 g in 38 s");
        assert_eq!(yesterday.short, "Yesterday · 36.0 g · 38 s");
        assert_eq!(
            label(&shot(1, None), 120, "g").long,
            "your shot from today, 38 s"
        );
        assert_eq!(
            label(&shot(1, Some(36.0)), 120, "oz").short,
            "Today · 1.27 oz · 38 s"
        );
        for (days, want) in [
            (-1, "Today"),
            (2, "2 days ago"),
            (13, "13 days ago"),
            (14, "2 weeks ago"),
            (59, "8 weeks ago"),
            (60, "2 months ago"),
            (729, "24 months ago"),
            (730, "2 years ago"),
        ] {
            let short = label(&shot(days * 24, None), 0, "g").short;
            assert_eq!(short, format!("{want} · 38 s"), "{days}");
        }
        assert!(behind_label_json("{}", "{}").is_err());
    }

    #[test]
    fn the_shots_day_is_by_its_own_offset_across_a_clock_change() {
        let when = |completed_at: i64, shot_tz: i32, now_ms: i64, tz: i32| {
            let shot = BehindShot {
                id: "a".into(),
                completed_at,
                yield_g: None,
                duration_ms: 30_000,
                points: Vec::new(),
            };
            let input = BehindLabelInput {
                now_ms,
                tz_offset_min: tz,
                shot_tz_offset_min: shot_tz,
                weight_unit: "g".into(),
            };
            shot.label(&input).short
        };
        // Berlin, spring: Saturday 27 March 2027, 23:30 at UTC+1, and Sunday 09:00 at UTC+2.
        let (shot, now) = (1_806_186_600_000, 1_806_217_200_000);
        assert_eq!(when(shot, 60, now, 120), "Yesterday \u{b7} 30 s");
        assert_eq!(when(shot, 120, now, 120), "Today \u{b7} 30 s", "by now's");
        // Autumn: Sunday 31 October 2027, 00:30 at UTC+2, and 20:00 at UTC+1.
        let (shot, now) = (1_824_935_400_000, 1_825_009_200_000);
        assert_eq!(when(shot, 120, now, 60), "Today \u{b7} 30 s");
        assert_eq!(when(shot, 60, now, 60), "Yesterday \u{b7} 30 s", "by now's");
    }

    #[test]
    fn a_pair_takes_the_profile_the_core_holds_else_the_selected_one() {
        let sel = ShotSelections {
            bean: Some(ShotBean {
                bean_id: Some("bag".into()),
                name: "Halo".into(),
                roaster_name: Some("Moss".into()),
                ..ShotBean::default()
            }),
            profile_id: Some("picked".into()),
            profile_name: Some("Turbo".into()),
            ..ShotSelections::default()
        };
        let id = |held: Option<(&str, &str)>| {
            let held = held.map(|(id, name)| CremaProfile {
                id: id.to_owned(),
                name: name.to_owned(),
                ..crate::blank_profile(&crate::BrewDefaults::default())
            });
            ShotPair::of(held.as_ref(), &sel).map(|p| p.profile_id)
        };
        assert_eq!(id(Some(("step", "Step"))).as_deref(), Some("step"));
        assert_eq!(id(None).as_deref(), Some("picked"));
        assert_eq!(id(Some(("", "Turbo"))).as_deref(), Some("picked"));
        assert_eq!(id(Some(("", "Another"))), None, "another app's profile");
        assert_eq!(ShotPair::of(None, &ShotSelections::default()), None);
        let bag = ShotPair::of(None, &sel).unwrap();
        assert_eq!(bag.bean_name.as_deref(), Some("Halo"));
    }
}
