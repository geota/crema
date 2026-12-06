//! Outgoing webhooks, the rules both shells send by (#661, X19): which URLs
//! Crema will POST to, which events go out, and the body's shape.
//!
//! The URL rule is web's (`#lib/services/webhook-url`, SEC2), stricter where a
//! hand parser can't follow the WHATWG one: `https://` with a host, or plain
//! `http://` only to this device (`localhost`, `127.0.0.1`, `[::1]`); no
//! user info (`user@`), no backslash, no whitespace, control or format
//! character anywhere, so the host a dialog shows is the host that is sent
//! to. Both shells check it in the Settings field and again at the send.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use typeshare::typeshare;

use crate::app_settings::{CommonSettings, sanitize_common_settings};

/// Which events send a webhook. Web's defaults: a completed shot and a
/// machine error on, the rest off.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WebhookEvents {
    pub shot_completed: bool,
    pub machine_error: bool,
    pub profile_uploaded: bool,
    pub scale_connected: bool,
    pub de1_connected: bool,
}

impl Default for WebhookEvents {
    fn default() -> Self {
        Self {
            shot_completed: true,
            machine_error: true,
            profile_uploaded: false,
            scale_connected: false,
            de1_connected: false,
        }
    }
}

impl WebhookEvents {
    /// Whether `event_type` (the wire name, `shotCompleted` …) is on.
    #[must_use]
    pub fn on(&self, event_type: &str) -> bool {
        match event_type {
            "shotCompleted" => self.shot_completed,
            "machineError" => self.machine_error,
            "profileUploaded" => self.profile_uploaded,
            "scaleConnected" => self.scale_connected,
            "de1Connected" => self.de1_connected,
            _ => false,
        }
    }
}

/// What the URL rule says about a typed or stored URL.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebhookUrlVerdict {
    /// Crema will POST to it.
    pub allowed: bool,
    /// The URL to store and send to (scheme and host lowercased), when allowed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normalized: Option<String>,
    /// Why not, in a sentence the Settings field shows. `None` when allowed
    /// or blank.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

const LOOPBACK: [&str; 3] = ["localhost", "127.0.0.1", "[::1]"];

/// The URL rule for `raw` (trimmed). A blank URL is not allowed, with no
/// reason: nothing is configured.
#[must_use]
pub fn webhook_url_verdict(raw: &str) -> WebhookUrlVerdict {
    let refuse = |why: &str| WebhookUrlVerdict {
        allowed: false,
        normalized: None,
        reason: Some(why.to_owned()),
    };
    let s = raw.trim();
    if s.is_empty() {
        return WebhookUrlVerdict {
            allowed: false,
            normalized: None,
            reason: None,
        };
    }
    if s.chars()
        .any(|c| c.is_whitespace() || c.is_control() || is_format(c) || c == '\\')
    {
        return refuse("The URL has a space or a hidden character in it.");
    }
    let lower = s.to_ascii_lowercase();
    let (scheme, rest) = if lower.starts_with("https://") {
        ("https", &s[8..])
    } else if lower.starts_with("http://") {
        ("http", &s[7..])
    } else {
        return refuse("Use an https:// address (http:// only to localhost).");
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    if authority.contains('@') {
        return refuse("The URL can't carry a user name or password.");
    }
    let host = host_of(authority).to_ascii_lowercase();
    if !ascii_host(&host) || !valid_port(authority) {
        return refuse("The URL has no valid host.");
    }
    if scheme == "http" && !LOOPBACK.contains(&host.as_str()) {
        return refuse("Use an https:// address (http:// only to localhost).");
    }
    let port = &authority[host_of(authority).len()..];
    let path = if tail.is_empty() { "/" } else { tail };
    WebhookUrlVerdict {
        allowed: true,
        normalized: Some(format!("{scheme}://{host}{port}{path}")),
        reason: None,
    }
}

/// The authority's host, an IPv6 literal kept in its brackets.
fn host_of(authority: &str) -> &str {
    if authority.starts_with('[') {
        return authority.find(']').map_or(authority, |i| &authority[..=i]);
    }
    authority.split(':').next().unwrap_or("")
}

/// A host the dialog can show as it is sent: ASCII letters, digits, `-` and
/// `.`, or an IPv6 literal in brackets. A non-ASCII name could be a lookalike
/// of another (its `xn--` form is accepted).
fn ascii_host(host: &str) -> bool {
    if let Some(inner) = host.strip_prefix('[') {
        return inner.strip_suffix(']').is_some_and(|ip| {
            !ip.is_empty()
                && ip
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.')
        });
    }
    !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
}

/// The authority's port, if any, is a number from 1 to 65535.
fn valid_port(authority: &str) -> bool {
    let rest = &authority[host_of(authority).len()..];
    match rest.strip_prefix(':') {
        None => rest.is_empty(),
        Some(p) => {
            !p.is_empty()
                && p.bytes().all(|b| b.is_ascii_digit())
                && p.parse::<u16>().is_ok_and(|n| n > 0)
        }
    }
}

/// A Unicode format character (Cf): zero-width and bidi controls.
fn is_format(c: char) -> bool {
    matches!(c, '\u{00AD}' | '\u{0600}'..='\u{0605}' | '\u{061C}' | '\u{06DD}' | '\u{070F}' | '\u{180E}'
        | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206F}'
        | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}')
}

/// [`webhook_url_verdict`] over JSON: `{"url": "…"}` in, the verdict out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn webhook_url_verdict_json(input_json: &str) -> Result<String, String> {
    #[derive(Deserialize)]
    struct In {
        url: String,
    }
    let i: In = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&webhook_url_verdict(&i.url)).map_err(|e| e.to_string())
}

/// [`webhook_target`]'s input: the user's webhook settings and the event.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebhookTargetInput {
    pub enabled: bool,
    pub url: String,
    #[serde(default)]
    pub events: WebhookEvents,
    pub event_type: String,
}

/// Where `event_type` is POSTed, or `None`: webhooks off, no allowed URL, or
/// the event switched off. Checked at the send, so a URL that arrived some
/// other way (an import, an older backup) is checked again.
#[must_use]
pub fn webhook_target(input: &WebhookTargetInput) -> Option<String> {
    if !input.enabled || !input.events.on(&input.event_type) {
        return None;
    }
    webhook_url_verdict(&input.url).normalized
}

/// [`webhook_target`] over JSON: the input in, the URL (or `null`) out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn webhook_target_json(input_json: &str) -> Result<String, String> {
    let i: WebhookTargetInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&webhook_target(&i)).map_err(|e| e.to_string())
}

/// A backup's webhook settings that a restore holds for the user's OK.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeldWebhook {
    /// The send switch on OK.
    pub enabled: bool,
    /// The URL stored on OK: the normalized form, or `""` to clear it.
    pub url: String,
    /// The event switches on OK.
    pub events: WebhookEvents,
    /// The host (with any port) the URL sends to, for the dialog. `None` when
    /// the URL is blank.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
}

const WEBHOOK_KEYS: [&str; 3] = ["webhookEnabled", "webhookUrl", "webhookEvents"];

/// What a restore holds back from `incoming` (a backup's `CommonSettings`
/// blob, possibly from someone else) so nothing is sent anywhere new without
/// the user's OK (review 05 P3-1). A shell applies the backup's other shared
/// settings and keeps this device's webhook values; it applies the returned
/// block only on an OK, and declining changes nothing.
///
/// Held: the switch turning on (even with the same URL), a different URL, or
/// different events, unless both switches stay off and the backup's URL is
/// blank, or neither side has a URL. This device's URL counts as blank when
/// the rule refuses it. A field the backup lacks (or holds as `null` or the wrong type)
/// reads as this device's. A URL the rule refuses offers nothing: a dialog
/// must never switch on a webhook it can't name.
#[must_use]
pub fn webhook_restore_hold(current: &Value, incoming: &Value) -> Option<HeldWebhook> {
    held_webhook(&sanitize_common_settings(current), incoming)
}

fn held_webhook(now: &CommonSettings, incoming: &Value) -> Option<HeldWebhook> {
    let fields = incoming.as_object()?;
    let field = |k: &str| fields.get(k).filter(|v| !v.is_null());
    if !WEBHOOK_KEYS.iter().any(|k| field(k).is_some()) {
        return None;
    }
    let cur_enabled = now.webhook_enabled.unwrap_or(false);
    // This device's URL as the send gate reads it: one the rule refuses (stored
    // before the rule) counts as blank, so a dialog never names it.
    let cur_url = now
        .webhook_url
        .as_deref()
        .and_then(|u| webhook_url_verdict(u).normalized)
        .unwrap_or_default();
    let cur_events = now.webhook_events.unwrap_or_default();
    let url = match field("webhookUrl").and_then(Value::as_str) {
        None => cur_url.clone(),
        Some(raw) if raw.trim().is_empty() => String::new(),
        Some(raw) => webhook_url_verdict(raw).normalized?,
    };
    let enabled = field("webhookEnabled")
        .and_then(Value::as_bool)
        .unwrap_or(cur_enabled);
    let events = merged_events(cur_events, field("webhookEvents"));
    let unchanged = enabled == cur_enabled && url == cur_url && events == cur_events;
    // Nothing would be sent anywhere new: both off with no URL in the backup,
    // or no URL on either side (a switch alone can't send).
    if unchanged
        || (!enabled && !cur_enabled && url.is_empty())
        || (url.is_empty() && cur_url.is_empty())
    {
        return None;
    }
    let host = (!url.is_empty()).then(|| url_host(&url).to_owned());
    Some(HeldWebhook {
        enabled,
        url,
        events,
        host,
    })
}

/// `current` with each event switch the backup sets (a bool under a known
/// name) taken from it.
fn merged_events(current: WebhookEvents, incoming: Option<&Value>) -> WebhookEvents {
    let Some(given) = incoming.and_then(Value::as_object) else {
        return current;
    };
    let Ok(Value::Object(mut map)) = serde_json::to_value(current) else {
        return current;
    };
    for (k, v) in given {
        if v.is_boolean() && map.contains_key(k) {
            map.insert(k.clone(), v.clone());
        }
    }
    serde_json::from_value(Value::Object(map)).unwrap_or(current)
}

/// A normalized URL's host and port: from after `://` to the path, query or
/// fragment.
fn url_host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    &rest[..end]
}

/// [`webhook_restore_hold`] over JSON: `{"current": <this device's
/// CommonSettings>, "incoming": <the backup's CommonSettings blob>}` in, a
/// [`HeldWebhook`] (or `null`) out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn webhook_restore_hold_json(input_json: &str) -> Result<String, String> {
    #[derive(Deserialize)]
    struct In {
        current: Value,
        incoming: Value,
    }
    let i: In = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&webhook_restore_hold(&i.current, &i.incoming)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(url: &str) -> String {
        webhook_url_verdict(url)
            .normalized
            .unwrap_or_else(|| panic!("{url} refused"))
    }
    fn no(url: &str) {
        assert!(!webhook_url_verdict(url).allowed, "{url} allowed");
    }

    #[test]
    fn https_anywhere_and_http_only_to_this_device() {
        assert_eq!(
            ok("https://Hooks.Example.com/x?y=1"),
            "https://hooks.example.com/x?y=1"
        );
        assert_eq!(ok("  https://example.com  "), "https://example.com/");
        assert_eq!(
            ok("http://localhost:8080/hook"),
            "http://localhost:8080/hook"
        );
        assert_eq!(ok("http://127.0.0.1/"), "http://127.0.0.1/");
        assert_eq!(ok("http://[::1]:9000"), "http://[::1]:9000/");
        no("http://example.com/");
        no("http://localhost.evil.com/");
        no("ftp://example.com/");
        no("example.com");
    }

    #[test]
    fn what_could_hide_the_real_host_is_refused() {
        no("http://localhost@evil.com/");
        no("https://user:pass@example.com/");
        no("https://evil.com\\@good.com/");
        no("https://exa mple.com/");
        no("https://example.com/\tx");
        no("https://exa\u{200B}mple.com/");
        no("https://\u{202E}moc.elpmaxe/");
        no("https:///path");
        no("https://example.com:99999/");
        no("https://example.com:/");
        // A non-ASCII name could be a lookalike: only its xn-- form is taken.
        no("https://\u{0435}xample.com/");
        assert_eq!(
            ok("https://xn--xample-2of.com/h"),
            "https://xn--xample-2of.com/h"
        );
        no("https://exa%2emple.com/");
        no("https://[]/");
        no("https://[::1/");
    }

    #[test]
    fn a_blank_url_is_nothing_configured() {
        let v = webhook_url_verdict("   ");
        assert!(!v.allowed);
        assert_eq!(v.reason, None);
    }

    #[test]
    fn the_target_needs_webhooks_on_the_event_on_and_an_allowed_url() {
        let input = |enabled: bool, url: &str, event: &str| WebhookTargetInput {
            enabled,
            url: url.to_owned(),
            events: WebhookEvents::default(),
            event_type: event.to_owned(),
        };
        assert_eq!(
            webhook_target(&input(true, "https://e.com/h", "shotCompleted")),
            Some("https://e.com/h".to_owned())
        );
        assert_eq!(
            webhook_target(&input(false, "https://e.com/h", "shotCompleted")),
            None
        );
        assert_eq!(
            webhook_target(&input(true, "https://e.com/h", "scaleConnected")),
            None
        );
        assert_eq!(
            webhook_target(&input(true, "http://e.com/h", "shotCompleted")),
            None
        );
        assert_eq!(
            webhook_target(&input(true, "https://e.com/h", "nonsense")),
            None
        );
    }

    fn hold(current: &Value, incoming: &Value) -> Option<HeldWebhook> {
        webhook_restore_hold(current, incoming)
    }

    #[test]
    fn a_backup_switching_webhooks_on_is_held_with_its_host() {
        let device_off = serde_json::json!({});
        let backup = serde_json::json!({
            "webhookEnabled": true,
            "webhookUrl": "https://Hooks.Example.com:8443/in?k=1",
        });
        let held = hold(&device_off, &backup).expect("held");
        assert!(held.enabled);
        assert_eq!(held.url, "https://hooks.example.com:8443/in?k=1");
        assert_eq!(held.host.as_deref(), Some("hooks.example.com:8443"));
        assert_eq!(held.events, WebhookEvents::default());
    }

    #[test]
    fn the_switch_on_with_the_same_url_is_still_held() {
        let device = serde_json::json!({"webhookEnabled": false, "webhookUrl": "https://e.com/h"});
        let backup = serde_json::json!({"webhookEnabled": true, "webhookUrl": "https://e.com/h"});
        let held = hold(&device, &backup).expect("held");
        assert!(held.enabled);
        assert_eq!(held.host.as_deref(), Some("e.com"));
    }

    #[test]
    fn nothing_new_is_not_held() {
        let device = serde_json::json!({"webhookEnabled": true, "webhookUrl": "https://e.com/h"});
        // The same values.
        assert_eq!(hold(&device, &device), None);
        // A backup from before the fields (or from an older Android).
        assert_eq!(hold(&device, &serde_json::json!({"autoTare": false})), None);
        // Explicit nulls read as absent.
        assert_eq!(
            hold(
                &device,
                &serde_json::json!({"webhookEnabled": null, "webhookUrl": null})
            ),
            None
        );
        // Both off and the backup's URL blank: nothing would be sent.
        let off = serde_json::json!({});
        let blank = serde_json::json!({"webhookEnabled": false, "webhookUrl": "  ",
            "webhookEvents": {"scaleConnected": true}});
        assert_eq!(hold(&off, &blank), None);
    }

    #[test]
    fn a_url_the_rule_refuses_offers_nothing() {
        let off = serde_json::json!({});
        for url in [
            "http://evil.com/x",
            "https://user@evil.com/",
            "https://evil.com\t/",
            "https://e\u{200B}vil.com/",
            "https://\u{0435}vil.com/",
        ] {
            let backup = serde_json::json!({"webhookEnabled": true, "webhookUrl": url});
            assert_eq!(hold(&off, &backup), None, "{url}");
        }
    }

    #[test]
    fn missing_or_wrong_typed_fields_read_as_the_devices() {
        let device = serde_json::json!({
            "webhookEnabled": true,
            "webhookUrl": "https://mine.example/h",
            "webhookEvents": {"shotCompleted": false, "de1Connected": true},
        });
        // Only events, partly: merged over this device's.
        let backup = serde_json::json!({"webhookEvents": {"scaleConnected": true, "bogus": true,
            "machineError": "yes"}});
        let held = hold(&device, &backup).expect("held");
        assert!(held.enabled);
        assert_eq!(held.url, "https://mine.example/h");
        assert_eq!(
            held.events,
            WebhookEvents {
                shot_completed: false,
                machine_error: true,
                profile_uploaded: false,
                scale_connected: true,
                de1_connected: true,
            }
        );
        // A wrong-typed switch and URL keep this device's; the events differ.
        let odd = serde_json::json!({"webhookEnabled": "true", "webhookUrl": 7,
            "webhookEvents": {"shotCompleted": true}});
        let held = hold(&device, &odd).expect("held");
        assert!(held.enabled);
        assert_eq!(held.url, "https://mine.example/h");
        assert!(held.events.shot_completed);
    }

    #[test]
    fn a_url_without_a_switch_keeps_this_devices_switch() {
        let held = hold(
            &serde_json::json!({}),
            &serde_json::json!({"webhookUrl": "https://e.com/h"}),
        )
        .expect("held");
        assert!(!held.enabled);
        assert_eq!(held.host.as_deref(), Some("e.com"));
    }

    #[test]
    fn a_switch_with_no_url_on_either_side_holds_nothing() {
        let on = serde_json::json!({"webhookEnabled": true});
        assert_eq!(hold(&serde_json::json!({}), &on), None);
        // This device's URL predates the rule and is refused: it counts as blank.
        assert_eq!(
            hold(
                &serde_json::json!({"webhookUrl": "http://evil.example/x"}),
                &on
            ),
            None
        );
        // A stored URL in another spelling of the same address is the same URL.
        let device = serde_json::json!({"webhookEnabled": true, "webhookUrl": "HTTPS://E.com"});
        assert_eq!(
            hold(
                &device,
                &serde_json::json!({"webhookUrl": "https://e.com/"})
            ),
            None
        );
    }

    #[test]
    fn clearing_or_switching_off_is_asked_too() {
        let device = serde_json::json!({"webhookEnabled": true, "webhookUrl": "https://e.com/h"});
        let held = hold(
            &device,
            &serde_json::json!({"webhookEnabled": false, "webhookUrl": ""}),
        )
        .expect("held");
        assert!(!held.enabled);
        assert_eq!(held.url, "");
        assert_eq!(held.host, None);
    }
}
