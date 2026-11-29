//! "Send logs to Decent support": the body of de1app's `applog_upload`
//! plugin (`de1plus/plugins/applog_upload/plugin.tcl`) and the classification
//! of its reply, shared by both shells.
//!
//! ```text
//! POST https://decentespresso.com/support/api/applog_upload
//!      Basic email:token (the linked account, as shot_upload)
//!      Content-Type: application/json; charset=utf-8
//!      {"app":…,"appVersion":…,"sn":…,"firmwareVersion":…,
//!       "uploadedAt":<epoch s>,"fromTs":<epoch s>,"toTs":<epoch s>,"log":…}
//! ```
//!
//! The keys, their order and their types are the plugin's `_build_json`
//! (`plugin.tcl:188-194`). `app` names the sender, so support can tell a
//! Crema log from a de1app one. Control characters other than tab, newline,
//! form feed and carriage return are dropped, as its `_json_str` does
//! (`:183-186`). The
//! server rejects bodies over about 1 MB (413, `:129-138`), so the log keeps
//! its newest lines up to [`APPLOG_MAX_LOG_BYTES`]; whole lines only.
//!
//! Crema sends only when the user asks — no hourly upload, no watermark —
//! and only with a linked account and a known serial, as the plugin
//! requires (`:249-266`).

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// The upload's path on [`crate::decent_wire::DECENT_BASE`].
pub const APPLOG_UPLOAD_PATH: &str = "/support/api/applog_upload";

/// The most log text one upload carries, bytes: under the plugin's
/// `hard_cap` (950 000), leaving room for the envelope.
pub const APPLOG_MAX_LOG_BYTES: usize = 900_000;

/// What the shell knows when the user taps "Send logs".
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecentAppLogInput {
    /// The app's version, e.g. `"0.13.0"`.
    pub app_version: String,
    /// The DE1 serial ([`crate::decent_known_serial`]); the upload needs one.
    pub serial: String,
    /// The DE1 firmware build, or empty when unknown.
    pub firmware_version: String,
    /// The log, oldest line first.
    pub log: String,
    /// Unix seconds of the first line, or `None` when unknown (then `toTs`).
    #[typeshare(serialized_as = "Option<I64>")]
    pub from_ts: Option<i64>,
    /// Unix seconds now.
    #[typeshare(serialized_as = "I64")]
    pub now_s: i64,
}

/// The body to POST, and what the user is shown before sending it.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecentAppLogBody {
    /// The JSON body, the plugin's shape.
    pub json: String,
    /// Lines in the log sent.
    pub lines: u32,
    /// Log lines left out to stay under the size limit (the oldest).
    pub dropped_lines: u32,
    /// The log's size, bytes.
    pub log_bytes: u32,
}

/// The `applog_upload` reply, classified as the plugin does (`:291-307`).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content")]
pub enum DecentAppLogReply {
    /// 2xx: the server took it.
    Sent,
    /// 401 / 403: the linked account was refused; link it again.
    Rejected {
        /// The HTTP status.
        status: u16,
    },
    /// Anything else: try again later.
    Failed {
        /// The HTTP status.
        status: u16,
        /// The reply body, trimmed and cut to 200 characters.
        detail: String,
    },
}

/// Drop the control characters the plugin drops, `[\x00-\x08\x0b\x0e-\x1f]`
/// (`plugin.tcl:184`): tab, newline, form feed and carriage return stay.
fn clean(s: &str) -> String {
    s.chars()
        .filter(|c| !matches!(u32::from(*c), 0x00..=0x08 | 0x0b | 0x0e..=0x1f))
        .collect()
}

/// The newest whole lines of `log` that fit in `max` bytes, and how many
/// older lines were left out.
fn newest_lines(log: &str, max: usize) -> (String, u32, u32) {
    let lines: Vec<&str> = log.lines().collect();
    let mut kept = 0usize;
    let mut bytes = 0usize;
    for line in lines.iter().rev() {
        let next = bytes + line.len() + 1;
        if next > max {
            break;
        }
        bytes = next;
        kept += 1;
    }
    let start = lines.len() - kept;
    let mut out = String::with_capacity(bytes);
    for line in &lines[start..] {
        out.push_str(line);
        out.push('\n');
    }
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    (out, count(kept), count(start))
}

/// Build the upload body (see the module docs).
#[must_use]
pub fn decent_applog_body(input: &DecentAppLogInput) -> DecentAppLogBody {
    let (log, lines, dropped_lines) = newest_lines(&clean(&input.log), APPLOG_MAX_LOG_BYTES);
    let from_ts = input.from_ts.unwrap_or(input.now_s).min(input.now_s);
    // A map in insertion order would need serde_json's preserve_order; the
    // plugin's order is written out by hand instead, each value escaped by
    // serde_json.
    let s = |v: &str| serde_json::Value::String(clean(v)).to_string();
    let json = format!(
        "{{\"app\":\"crema\",\"appVersion\":{},\"sn\":{},\"firmwareVersion\":{},\"uploadedAt\":{},\"fromTs\":{},\"toTs\":{},\"log\":{}}}",
        s(&input.app_version),
        s(&input.serial),
        s(&input.firmware_version),
        input.now_s,
        from_ts,
        input.now_s,
        serde_json::Value::String(log.clone()),
    );
    DecentAppLogBody {
        json,
        lines,
        dropped_lines,
        log_bytes: u32::try_from(log.len()).unwrap_or(u32::MAX),
    }
}

/// Classify the reply (see [`DecentAppLogReply`]).
#[must_use]
pub fn decent_applog_reply(status: u16, body: &str) -> DecentAppLogReply {
    match status {
        200..=299 => DecentAppLogReply::Sent,
        401 | 403 => DecentAppLogReply::Rejected { status },
        _ => DecentAppLogReply::Failed {
            status,
            detail: body.trim().chars().take(200).collect(),
        },
    }
}

/// [`decent_applog_body`] as JSON in and out — the FFI / wasm boundary.
///
/// # Errors
///
/// The JSON error string when the input doesn't parse.
pub fn decent_applog_body_json(input_json: &str) -> Result<String, String> {
    let input: DecentAppLogInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&decent_applog_body(&input)).map_err(|e| e.to_string())
}

/// [`decent_applog_reply`] as JSON — the FFI / wasm boundary.
///
/// # Errors
///
/// Never in practice; the serializer's error string otherwise.
pub fn decent_applog_reply_json(status: u16, body: &str) -> Result<String, String> {
    serde_json::to_string(&decent_applog_reply(status, body)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(log: &str) -> DecentAppLogInput {
        DecentAppLogInput {
            app_version: "0.13.0".into(),
            serial: "SN123".into(),
            firmware_version: "1352".into(),
            log: log.into(),
            from_ts: Some(1_700_000_000),
            now_s: 1_700_000_100,
        }
    }

    #[test]
    fn the_body_is_the_plugins_shape_in_its_order() {
        let b = decent_applog_body(&input("12:00:01  a\n12:00:02  \"b\"\n"));
        assert_eq!(
            b.json,
            r#"{"app":"crema","appVersion":"0.13.0","sn":"SN123","firmwareVersion":"1352","uploadedAt":1700000100,"fromTs":1700000000,"toTs":1700000100,"log":"12:00:01  a\n12:00:02  \"b\"\n"}"#
        );
        assert_eq!((b.lines, b.dropped_lines), (2, 0));
        let v: serde_json::Value = serde_json::from_str(&b.json).unwrap();
        assert_eq!(v["uploadedAt"], 1_700_000_100);
    }

    #[test]
    fn control_characters_go_but_tabs_and_newlines_stay() {
        let b = decent_applog_body(&input("a\u{1}b\tc\u{1b}[0m\n"));
        let v: serde_json::Value = serde_json::from_str(&b.json).unwrap();
        assert_eq!(v["log"], "ab\tc[0m\n");
    }

    #[test]
    fn a_big_log_keeps_its_newest_whole_lines_under_the_cap() {
        let line = "x".repeat(999);
        let log = (0..2000)
            .map(|_| line.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let b = decent_applog_body(&input(&log));
        assert!(b.log_bytes as usize <= APPLOG_MAX_LOG_BYTES);
        assert_eq!(b.lines, 900);
        assert_eq!(b.dropped_lines, 1100);
        assert!(b.json.len() < 950_000);
    }

    #[test]
    fn an_unknown_start_is_now() {
        let mut i = input("a");
        i.from_ts = None;
        let v: serde_json::Value = serde_json::from_str(&decent_applog_body(&i).json).unwrap();
        assert_eq!(v["fromTs"], v["toTs"]);
    }

    #[test]
    fn the_reply_is_classified_as_the_plugin_does() {
        assert_eq!(
            decent_applog_reply(200, "{\"ok\":true}"),
            DecentAppLogReply::Sent
        );
        assert_eq!(
            decent_applog_reply(403, ""),
            DecentAppLogReply::Rejected { status: 403 }
        );
        assert_eq!(
            decent_applog_reply(413, " too big "),
            DecentAppLogReply::Failed {
                status: 413,
                detail: "too big".into()
            }
        );
    }

    #[test]
    fn the_json_adapters_round_trip() {
        let out = decent_applog_body_json(&serde_json::to_string(&input("a\n")).unwrap()).unwrap();
        let b: DecentAppLogBody = serde_json::from_str(&out).unwrap();
        assert_eq!(b.lines, 1);
        assert!(decent_applog_body_json("{}").is_err());
        assert_eq!(
            decent_applog_reply_json(204, "").unwrap(),
            r#"{"type":"Sent"}"#
        );
    }
}
