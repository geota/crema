//! The screensaver's weather row (#830, D4): the two Open-Meteo requests,
//! their replies, and the words on the card. No network here; the shell
//! fetches what these functions name.
//!
//! **Terms:** Open-Meteo's free API is for non-commercial use only, under
//! 10,000 calls a day, and its data is CC BY 4.0, so the credit
//! [`SAVER_WEATHER_CREDIT`] shows with the row.
//!
//! **What is sent:** the name typed to find a place, then only that place's
//! position, rounded to 2 decimals (about 1 km).

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// Non-commercial use only: see the terms above before this URL is used in
/// anything sold, or with subscriptions or ads.
const FORECAST_URL: &str = "https://api.open-meteo.com/v1/forecast";
/// The place search, under the same non-commercial terms.
const GEOCODING_URL: &str = "https://geocoding-api.open-meteo.com/v1/search";

/// The credit CC BY 4.0 asks for, as the card shows it.
pub const SAVER_WEATHER_CREDIT: &str = "weather: Open-Meteo.com";
/// A reading is fetched again once it is this old.
pub const SAVER_WEATHER_REFRESH_MS: i64 = 30 * 60_000;
/// The largest reply read, in bytes. A place search lists every postcode of a
/// city, so it is far larger than a forecast.
pub const SAVER_WEATHER_REPLY_MAX: usize = 256 * 1024;

/// Past this a refresh was missed, and the row says when it was read.
const LATE_MS: i64 = SAVER_WEATHER_REFRESH_MS + 5 * 60_000;
/// Past this the row hides.
const KEEP_MS: i64 = 3 * 60 * 60_000;
/// The most places a search offers.
const PLACES_MAX: usize = 5;
/// The longest place name kept or searched, in characters.
const NAME_MAX: usize = 80;

/// A place the user chose, its position rounded to 2 decimals.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaverPlace {
    /// "Lisbon".
    pub name: String,
    /// "Lisbon, Portugal"; with its region when two results read the same.
    pub label: String,
    pub latitude: f64,
    pub longitude: f64,
}

impl SaverPlace {
    fn position(&self) -> Option<(f64, f64)> {
        position(self.latitude, self.longitude)
    }
}

/// The glyph beside the weather, for the shell's own icon set.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SaverWeatherIcon {
    Sun,
    Moon,
    CloudSun,
    CloudMoon,
    Cloud,
    Fog,
    Rain,
    Snow,
    Thunder,
}

/// One forecast reading, as the shell keeps it on the device.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaverWeather {
    /// The position it was read for: another place's reading never shows.
    pub latitude: f64,
    pub longitude: f64,
    #[typeshare(serialized_as = "I64")]
    pub at_unix_ms: i64,
    pub temp_c: f32,
    pub high_c: Option<f32>,
    pub low_c: Option<f32>,
    /// The WMO weather code; `None` when the reply had none.
    pub code: Option<u8>,
    pub night: bool,
}

/// The weather row of the overlay card.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaverWeatherLine {
    pub text: String,
    pub icon: Option<SaverWeatherIcon>,
    /// Shown on the card whenever the row is on.
    pub credit: String,
}

fn position(latitude: f64, longitude: f64) -> Option<(f64, f64)> {
    let valid = (-90.0..=90.0).contains(&latitude) && (-180.0..=180.0).contains(&longitude);
    // `+ 0.0` turns -0.0 into 0.0.
    let round = |v: f64| (v * 100.0).round() / 100.0 + 0.0;
    valid.then(|| (round(latitude), round(longitude)))
}

fn clean_name(name: &str) -> Option<String> {
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    let name: String = name.trim().chars().take(NAME_MAX).collect();
    (!name.is_empty()).then_some(name)
}

fn query_encoded(text: &str) -> String {
    use std::fmt::Write as _;
    text.bytes().fold(String::new(), |mut out, b| {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
        out
    })
}

/// The search for a typed place; `None` for a blank name.
#[must_use]
pub fn saver_place_search_url(name: &str) -> Option<String> {
    let name = clean_name(name)?;
    Some(format!(
        "{GEOCODING_URL}?name={}&count={PLACES_MAX}",
        query_encoded(&name)
    ))
}

/// The forecast request for a place: its rounded position and nothing else
/// about the person or the device. `None` for a position off the globe.
#[must_use]
pub fn saver_weather_url(place: &SaverPlace) -> Option<String> {
    let (latitude, longitude) = place.position()?;
    Some(format!(
        "{FORECAST_URL}?latitude={latitude:.2}&longitude={longitude:.2}\
         &current=temperature_2m,weather_code,is_day\
         &daily=temperature_2m_max,temperature_2m_min&forecast_days=1&timezone=auto"
    ))
}

#[derive(Deserialize)]
struct PlacesReply {
    /// Absent when nothing matched.
    #[serde(default)]
    results: Vec<PlaceReply>,
}

#[derive(Deserialize)]
struct PlaceReply {
    name: String,
    latitude: f64,
    longitude: f64,
    country: Option<String>,
    admin1: Option<String>,
}

fn parsed<T: serde::de::DeserializeOwned>(reply: &str) -> Option<T> {
    if reply.len() > SAVER_WEATHER_REPLY_MAX {
        return None;
    }
    serde_json::from_str(reply).ok()
}

/// The places in a search's reply; empty when nothing matched, `None` when
/// the reply can't be read.
#[must_use]
pub fn saver_places(reply: &str) -> Option<Vec<SaverPlace>> {
    // An error reply is an object too: it isn't "nothing matched".
    let value: serde_json::Value = parsed(reply)?;
    if value.get("error").is_some() {
        return None;
    }
    let reply: PlacesReply = serde_json::from_value(value).ok()?;
    let found: Vec<(PlaceReply, (f64, f64))> = reply
        .results
        .into_iter()
        .filter_map(|r| {
            let at = position(r.latitude, r.longitude)?;
            let cleaned = PlaceReply {
                name: clean_name(&r.name)?,
                admin1: r.admin1.as_deref().and_then(clean_name),
                country: r.country.as_deref().and_then(clean_name),
                ..r
            };
            Some((cleaned, at))
        })
        .take(PLACES_MAX)
        .collect();
    let reads_twice = |place: &PlaceReply| {
        found
            .iter()
            .filter(|(p, _)| p.name == place.name && p.country == place.country)
            .count()
            > 1
    };
    Some(
        found
            .iter()
            .map(|(place, (latitude, longitude))| {
                let region = place.admin1.as_ref().filter(|_| reads_twice(place));
                let label = [Some(&place.name), region, place.country.as_ref()]
                    .into_iter()
                    .flatten()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(", ");
                SaverPlace {
                    name: place.name.clone(),
                    label,
                    latitude: *latitude,
                    longitude: *longitude,
                }
            })
            .collect(),
    )
}

#[derive(Deserialize)]
struct ForecastReply {
    current: CurrentReply,
    daily: Option<DailyReply>,
}

#[derive(Deserialize)]
struct CurrentReply {
    temperature_2m: f32,
    weather_code: Option<u8>,
    is_day: Option<u8>,
}

#[derive(Deserialize)]
struct DailyReply {
    #[serde(default)]
    temperature_2m_max: Vec<Option<f32>>,
    #[serde(default)]
    temperature_2m_min: Vec<Option<f32>>,
}

/// The reading in a forecast's reply. `None` when it can't be read or has no
/// believable temperature, so the last one stays.
#[must_use]
pub fn saver_weather(reply: &str, place: &SaverPlace, at_unix_ms: i64) -> Option<SaverWeather> {
    let believable = |t: &f32| (-100.0..=70.0).contains(t);
    let reply: ForecastReply = parsed(reply)?;
    let (latitude, longitude) = place.position()?;
    let first = |days: &[Option<f32>]| days.first().copied().flatten().filter(believable);
    Some(SaverWeather {
        latitude,
        longitude,
        at_unix_ms,
        temp_c: Some(reply.current.temperature_2m).filter(believable)?,
        high_c: reply
            .daily
            .as_ref()
            .and_then(|d| first(&d.temperature_2m_max)),
        low_c: reply
            .daily
            .as_ref()
            .and_then(|d| first(&d.temperature_2m_min)),
        code: reply.current.weather_code,
        night: reply.current.is_day == Some(0),
    })
}

/// A WMO code's words and glyph; `None` for a code that isn't in the table.
fn condition(code: u8, night: bool) -> Option<(&'static str, SaverWeatherIcon)> {
    use SaverWeatherIcon as I;
    let clear = if night { I::Moon } else { I::Sun };
    let partly = if night { I::CloudMoon } else { I::CloudSun };
    Some(match code {
        0 => ("clear", clear),
        1 => ("mostly clear", clear),
        2 => ("partly cloudy", partly),
        3 => ("overcast", I::Cloud),
        45 | 48 => ("fog", I::Fog),
        51 | 53 | 55 => ("drizzle", I::Rain),
        56 | 57 => ("freezing drizzle", I::Rain),
        61 => ("light rain", I::Rain),
        63 => ("rain", I::Rain),
        65 => ("heavy rain", I::Rain),
        66 | 67 => ("freezing rain", I::Rain),
        71 => ("light snow", I::Snow),
        73 => ("snow", I::Snow),
        75 => ("heavy snow", I::Snow),
        77 => ("snow grains", I::Snow),
        80 => ("light showers", I::Rain),
        81 => ("showers", I::Rain),
        82 => ("heavy showers", I::Rain),
        85 | 86 => ("snow showers", I::Snow),
        95 => ("thunderstorm", I::Thunder),
        96 | 99 => ("thunderstorm with hail", I::Thunder),
        _ => return None,
    })
}

fn is_for(weather: &SaverWeather, place: &SaverPlace) -> bool {
    place.position() == position(weather.latitude, weather.longitude)
}

/// How long until `weather` should be fetched again, ms: 0 is now. A missing
/// reading, another place's, or one from the future (the clock was set back)
/// is due now.
#[must_use]
pub fn saver_weather_due_ms(
    weather: Option<&SaverWeather>,
    place: &SaverPlace,
    now_unix_ms: i64,
) -> i64 {
    due_ms(
        weather.filter(|w| is_for(w, place)).map(|w| w.at_unix_ms),
        now_unix_ms,
    )
}

/// The saver's refresh rule, for the weather and each feed.
pub(crate) fn due_ms(read_at_unix_ms: Option<i64>, now_unix_ms: i64) -> i64 {
    read_at_unix_ms
        .map(|at| now_unix_ms.saturating_sub(at))
        .filter(|age| *age >= 0)
        .map_or(0, |age| (SAVER_WEATHER_REFRESH_MS - age).max(0))
}

/// The weather row: "14° light rain · 17° / 9°". Once a refresh was missed it
/// is only the temperature and its time, "14° · 9:30"; past 3 h, nothing.
/// `read_at` is the reading's time as the shell writes clock times.
#[must_use]
pub fn saver_weather_line(
    weather: &SaverWeather,
    place: &SaverPlace,
    fahrenheit: bool,
    read_at: &str,
    now_unix_ms: i64,
) -> Option<SaverWeatherLine> {
    let age = now_unix_ms.saturating_sub(weather.at_unix_ms);
    if !is_for(weather, place) || !(0..=KEEP_MS).contains(&age) {
        return None;
    }
    let degrees = |c: f32| {
        let t = if fahrenheit { c * 9.0 / 5.0 + 32.0 } else { c };
        // `+ 0.0`: "0°", never "-0°".
        format!("{:.0}°", t.round() + 0.0)
    };
    let now = degrees(weather.temp_c);
    let known = weather.code.and_then(|c| condition(c, weather.night));
    let text = if age > LATE_MS {
        format!("{now} · {read_at}")
    } else {
        let mut text = now;
        if let Some((words, _)) = known {
            text = format!("{text} {words}");
        }
        if let (Some(high), Some(low)) = (weather.high_c, weather.low_c) {
            text = format!("{text} · {} / {}", degrees(high), degrees(low));
        }
        text
    };
    Some(SaverWeatherLine {
        text,
        icon: known.map(|(_, icon)| icon),
        credit: SAVER_WEATHER_CREDIT.to_owned(),
    })
}

// ── The shells' JSON bridges ─────────────────────────────────────────────

pub(crate) fn bridge<I: serde::de::DeserializeOwned, O: Serialize>(
    input_json: &str,
    f: impl FnOnce(I) -> O,
) -> Result<String, String> {
    let input = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&f(input)).map_err(|e| e.to_string())
}

/// JSON bridge for [`saver_place_search_url`]: a name in, a URL or `null` out.
///
/// # Errors
/// Invalid input JSON.
pub fn saver_place_search_url_json(input_json: &str) -> Result<String, String> {
    bridge(input_json, |name: String| saver_place_search_url(&name))
}

/// JSON bridge for [`saver_weather_url`]: a `SaverPlace` in, a URL or `null`
/// out.
///
/// # Errors
/// Invalid input JSON.
pub fn saver_weather_url_json(input_json: &str) -> Result<String, String> {
    bridge(input_json, |place: SaverPlace| saver_weather_url(&place))
}

/// JSON bridge for [`saver_places`]: the reply's text in, `SaverPlace`s or
/// `null` out.
///
/// # Errors
/// Invalid input JSON.
pub fn saver_places_json(input_json: &str) -> Result<String, String> {
    bridge(input_json, |reply: String| saver_places(&reply))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadingInput {
    reply: String,
    place: SaverPlace,
    at_unix_ms: i64,
}

/// JSON bridge for [`saver_weather`]: `{ reply, place, atUnixMs }` in, a
/// `SaverWeather` or `null` out.
///
/// # Errors
/// Invalid input JSON.
pub fn saver_weather_json(input_json: &str) -> Result<String, String> {
    bridge(input_json, |i: ReadingInput| {
        saver_weather(&i.reply, &i.place, i.at_unix_ms)
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DueInput {
    weather: Option<SaverWeather>,
    place: SaverPlace,
    now_unix_ms: i64,
}

/// JSON bridge for [`saver_weather_due_ms`]: `{ weather, place, nowUnixMs }`
/// in, milliseconds out.
///
/// # Errors
/// Invalid input JSON.
pub fn saver_weather_due_ms_json(input_json: &str) -> Result<String, String> {
    bridge(input_json, |i: DueInput| {
        saver_weather_due_ms(i.weather.as_ref(), &i.place, i.now_unix_ms)
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LineInput {
    weather: SaverWeather,
    place: SaverPlace,
    fahrenheit: bool,
    read_at: String,
    now_unix_ms: i64,
}

/// JSON bridge for [`saver_weather_line`]:
/// `{ weather, place, fahrenheit, readAt, nowUnixMs }` in, a
/// `SaverWeatherLine` or `null` out.
///
/// # Errors
/// Invalid input JSON.
pub fn saver_weather_line_json(input_json: &str) -> Result<String, String> {
    bridge(input_json, |i: LineInput| {
        saver_weather_line(
            &i.weather,
            &i.place,
            i.fahrenheit,
            &i.read_at,
            i.now_unix_ms,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lisbon() -> SaverPlace {
        SaverPlace {
            name: "Lisbon".into(),
            label: "Lisbon, Portugal".into(),
            latitude: 38.72,
            longitude: -9.14,
        }
    }

    #[test]
    fn the_request_carries_only_a_rounded_position() {
        let exact = SaverPlace {
            latitude: 38.716_67,
            longitude: -9.139_33,
            ..lisbon()
        };
        let url = saver_weather_url(&exact).unwrap();
        assert!(url.contains("latitude=38.72&longitude=-9.14&"), "{url}");
        assert!(!url.contains("Lisbon"), "{url}");
        let off = SaverPlace {
            latitude: 91.0,
            ..lisbon()
        };
        assert_eq!(saver_weather_url(&off), None);
        let nan = SaverPlace {
            longitude: f64::NAN,
            ..lisbon()
        };
        assert_eq!(saver_weather_url(&nan), None);
    }

    #[test]
    fn a_huge_or_malformed_reply_gives_no_reading() {
        let good = r#"{"current":{"temperature_2m":14.2,"weather_code":61}}"#;
        assert!(saver_weather(good, &lisbon(), 0).is_some());
        let huge = format!("{good}{}", " ".repeat(SAVER_WEATHER_REPLY_MAX));
        for bad in [
            huge.as_str(),
            "",
            "<html>",
            "[]",
            "{}",
            r#"{"current":{}}"#,
            r#"{"current":{"temperature_2m":"14"}}"#,
            r#"{"current":{"temperature_2m":1e9}}"#,
            r#"{"error":true,"reason":"limit"}"#,
        ] {
            assert_eq!(saver_weather(bad, &lisbon(), 0), None);
        }
    }
}
