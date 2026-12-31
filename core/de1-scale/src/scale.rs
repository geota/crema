//! The unifying [`Scale`] abstraction over every supported scale protocol.

use std::time::Duration;

use typeshare::typeshare;

use crate::acaia::{self, AcaiaDecoder};
use crate::decent_scale::DecentScale;
use crate::smartchef::SmartchefScale;
use crate::timemore::TimemoreDecoder;
use crate::{
    atomheart_eclair, bookoo, decent_scale, difluid, eureka_precisa, felicita, hiroia_jimmy, skale,
    smartchef, timemore, varia_aku,
};

pub use crate::decent_scale::DecentScaleFirmwareVersion;

/// The BLE UUIDs a scale's transport layer needs.
///
/// `Clone` but not `Copy`: three string slices (48 bytes) exceed the size
/// where implicit copies are a sensible default.
///
/// `#[typeshare]` + serde `Serialize` (behind the `serde` feature): the web
/// shell needs these UUIDs to know which Web Bluetooth characteristics to
/// subscribe to, so they cross the JSON bridge boundary.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ScaleUuids {
    /// GATT service UUID.
    pub service: &'static str,
    /// Characteristic weight notifications arrive on.
    pub weight_notify: &'static str,
    /// Characteristic commands are written to — equal to `weight_notify` for
    /// scales that use a single characteristic for both.
    pub command_write: &'static str,
    /// Whether `command_write` ALSO delivers notifications, so the shell should
    /// subscribe to it (beyond `weight_notify`). True only for a scale whose
    /// command characteristic pushes data back — the Bookoo (`ff12`, its
    /// serial / settings frames) and the Atomheart Eclair (its battery frame).
    /// False for a write-only command
    /// characteristic: enabling notifications on one (e.g. the Decent's `36f5`)
    /// fails at the GATT layer and crashes the connect, so the shell must skip
    /// it. Capability-driven — the core, which owns the protocol, decides.
    pub command_notifies: bool,
    /// Whether a failed subscription to `command_write` should be tolerated
    /// (logged, connect carries on) rather than failing the connect. True for
    /// the Atomheart Eclair, whose command-channel notifications carry only
    /// the battery — decaid subscribes best-effort ("battery updates
    /// disabled", `atomheart_scale.dart` `_registerConfigNotifications`).
    /// False for the Bookoo, whose settings UI depends on its responses.
    #[cfg_attr(feature = "serde", serde(default))]
    pub command_notify_optional: bool,
    /// A third characteristic that notifies on-scale button presses — today
    /// only the Skale II's `EF82` (de1app subscribes and logs it,
    /// `bluetooth.tcl:221`; Decenza emits `buttonPressed`). `None` for every
    /// other scale. The shell subscribes when present and forwards the bytes
    /// as `Source::ScaleButton`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub button_notify: Option<&'static str>,
    /// Whether `command_write` must be written WITHOUT response:
    /// - the gen-1/IPS Acaia — its command characteristic rejects
    ///   with-response writes (Decenza acaiascale.cpp:279-295 "IPS and Pyxis
    ///   require different write types");
    /// - the Timemore Dot (Decenza `timemorescale.cpp:165`);
    /// - the Skale II — it leaves acknowledged writes unanswered, and on
    ///   Android an unanswered request stalls every later GATT op until the
    ///   link drops mid-pour (Decenza b0c25e3e / #1965; decaid
    ///   `skale2_scale.dart:207-211` writes every command without response).
    ///
    /// Every other scale (incl. Pyxis) takes the shells' default write.
    #[cfg_attr(feature = "serde", serde(default))]
    pub command_write_no_response: bool,
    /// The scale's battery, for the models that serve it in the standard
    /// battery service. `None` for every other scale: it gets no such read.
    #[cfg_attr(feature = "serde", serde(default))]
    pub battery_read: Option<ScaleBatteryRead>,
    /// Whether to exchange the MTU after connecting, before subscribing. True
    /// for every Acaia: one can accept the link and stay silent until then
    /// (Acaia protocol §2.3). Best effort, whatever size results. Android
    /// asks; Core Bluetooth does it by itself and a web page can't.
    #[cfg_attr(feature = "serde", serde(default))]
    pub mtu_request: bool,
}

/// A battery level the shell reads from its own characteristic (the Skale II
/// and the Eureka Precisa, as decaid) and forwards as `Source::ScaleBattery`.
///
/// Best effort: the shell reads once the weight stream runs, only when the
/// scale has the service, with a time limit, and never makes the connect or
/// the weight wait for it. No answer means no battery is shown.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ScaleBatteryRead {
    /// GATT service UUID.
    pub service: &'static str,
    /// Characteristic to read.
    pub characteristic: &'static str,
    /// How long after a read that was answered to read again, in
    /// milliseconds. `None`: once a link.
    #[cfg_attr(feature = "serde", serde(default))]
    pub refresh_ms: Option<u32>,
}

/// The Bluetooth SIG battery service and its level characteristic (one byte,
/// percent).
const BATTERY_SERVICE_UUID: &str = "0000180f-0000-1000-8000-00805f9b34fb";
const BATTERY_LEVEL_UUID: &str = "00002a19-0000-1000-8000-00805f9b34fb";
/// decaid `skale2_scale.dart` `_batteryRefreshInterval`.
const SKALE_BATTERY_REFRESH_MS: u32 = 30 * 60 * 1000;

/// The **pre-connect** BLE scan filter set, shared across shells: the union of
/// every supported scale's advertised-name prefixes and GATT service UUIDs.
///
/// A scan happens *before* the core has identified the scale (so there is no
/// capability to gate on yet), and the core is the authority on which scales
/// exist — it owns [`Scale::identify`] — so it owns the scan filter set. A
/// shell lists `name_prefixes` in its scan filter and `service_uuids` in a Web
/// Bluetooth `optionalServices`, then connects and learns the exact per-model
/// characteristics from [`Scale::uuids`]. This keeps the scan generic instead
/// of each shell hardcoding one scale's UUIDs.
// Serialize only: emitted to the shells as JSON, never deserialised in Rust —
// `Deserialize` can't be derived for the `Vec<&'static str>` fields (a
// deserialised `&str` borrows the input, so it isn't `'static`).
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct ScaleScanUuids {
    /// Distinct GATT service UUIDs across all supported scales (deduplicated —
    /// several scales share `0000fff0`), the battery service some are read
    /// from included. For a Web Bluetooth `optionalServices`.
    pub service_uuids: Vec<&'static str>,
    /// Every advertised-name prefix [`Scale::identify`] matches a scale by.
    pub name_prefixes: Vec<&'static str>,
}

/// One row of the scan registry: the advertised-name `prefixes` a scale is
/// recognised by, and the [`Scale::from_label`] `label` that builds it. The
/// single source [`Scale::identify`] and [`Scale::scan_uuids`] both read, so
/// the scan filter set can never drift from what `identify` recognises.
struct ScaleScanEntry {
    prefixes: &'static [&'static str],
    label: &'static str,
}

/// Every scale Crema can identify, in the order [`Scale::identify`] tests them
/// (first prefix match wins — order is load-bearing for overlapping families
/// like Acaia Pyxis vs gen-1). Adding a scale = a row here + a
/// [`Scale::from_label`] arm.
const SCALE_SCAN: &[ScaleScanEntry] = &[
    ScaleScanEntry {
        // "Decenza" = the Decenza app's self-rebranded Half Decent Scale
        // (Decenza scalefactory.cpp:198-200) — covers users migrating over.
        prefixes: &["Decent Scale", "ButtsHaus Scale", "Decenza"],
        label: "Decent Scale",
    },
    ScaleScanEntry {
        prefixes: &["Skale"],
        label: "Skale II",
    },
    ScaleScanEntry {
        // "eCompass" = a Felicita rebrand (Decenza scalefactory.cpp:214-217).
        prefixes: &["FELICITA", "eCompass"],
        label: "Felicita Arc",
    },
    ScaleScanEntry {
        // "BKScale" alias per Decenza scalefactory.cpp:228-235. Keep the
        // prefixes narrow enough to exclude BOOKOO_EM (the Espresso Monitor
        // pressure sensor, not a scale).
        prefixes: &["BOOKOO_SC", "BKScale"],
        label: "Bookoo",
    },
    ScaleScanEntry {
        prefixes: &["PEARLS", "PEARL-", "LUNAR", "PYXIS"],
        label: "Acaia Pyxis",
    },
    ScaleScanEntry {
        prefixes: &["ACAIA", "PROCH"],
        label: "Acaia",
    },
    ScaleScanEntry {
        prefixes: &["ECLAIR"],
        label: "Atomheart Eclair",
    },
    ScaleScanEntry {
        // Units advertise as "Eureka…"/"Precisa…" too (Decenza
        // scalefactory.cpp:248-252) — the shared fff0 service can't rescue a
        // name miss, so the prefixes must carry the whole load.
        prefixes: &["CFS-9002", "Eureka", "Precisa"],
        label: "Eureka Precisa",
    },
    ScaleScanEntry {
        // Some units advertise the product name, not the module id
        // (Decenza scalefactory.cpp:254-257).
        prefixes: &["LSJ-001", "Solo Barista"],
        label: "Solo Barista",
    },
    ScaleScanEntry {
        // The Ti advertises its own 0x00DD service (distinctive, so a Ti is
        // also recognised by service) and the short name "MB Ti", which
        // carries neither "difluid" nor "microbalance" (Decenza e8577ff2,
        // scalefactory "mb ti"). Ahead of "Microbalance" so a "Microbalance
        // Ti" name doesn't fall through to the classic model.
        prefixes: &["Microbalance Ti", "MB Ti"],
        label: "Difluid Microbalance Ti",
    },
    ScaleScanEntry {
        prefixes: &["Microbalance"],
        label: "Difluid Microbalance",
    },
    ScaleScanEntry {
        // Timemore Dot (de1app PR #345 scans "TIMEMORE"; Decenza
        // scalefactory.cpp:269-271 matches case-insensitively).
        prefixes: &["TIMEMORE", "Timemore"],
        label: "Timemore Dot",
    },
    ScaleScanEntry {
        prefixes: &["smartchef"],
        label: "Smartchef",
    },
    ScaleScanEntry {
        prefixes: &["HIROIA JIMMY"],
        label: "Hiroia Jimmy",
    },
    ScaleScanEntry {
        // Broad prefixes: the family advertises "AKU MINI" / "AKU PRO" /
        // "AKU PLUS" / "Varia AKU" / bare "Varia…" (Decenza
        // scalefactory.cpp:264-267 matches contains("aku")|contains("varia");
        // the old narrow prefixes missed everything but the Mini).
        prefixes: &["AKU", "Varia"],
        label: "Varia Aku",
    },
];

/// Largest weight magnitude, in grams, a reading may carry. No supported
/// scale weighs more than a few kilograms; anything beyond this (or a
/// non-finite value) is a decode artefact — the Skale's `mantissa ×
/// 10^exponent` frame yields `inf` for exponent `0x7F` and `1e20` for
/// `0x14` — and is dropped before it reaches the core's weight pipeline
/// (cohort review 2026-10-25, 01 P2-4: the untared-cup guard ran before the
/// spike gate, so such a value reached the shells as a `null` weight).
pub const MAX_PLAUSIBLE_WEIGHT_G: f32 = 10_000.0;

/// Whether `weight_g` is a reading a real scale could report — see
/// [`MAX_PLAUSIBLE_WEIGHT_G`].
#[must_use]
pub fn is_plausible_weight(weight_g: f32) -> bool {
    weight_g.is_finite() && weight_g.abs() <= MAX_PLAUSIBLE_WEIGHT_G
}

/// One decoded scale notification.
///
/// Every scale reports a `weight_g`. A few scales report more in the same
/// notification: the Bookoo carries a native mass-flow rate, its own built-in
/// timer, and its live settings (beeper volume, auto-standby timeout, battery
/// charge, flow smoothing). Those extra fields are `Option` — `None` for the
/// scales that do not report them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScaleReading {
    /// Weight, grams.
    pub weight_g: f32,
    /// Scale-reported mass-flow rate, grams per second — `None` for scales
    /// that do not report a native flow rate. This is the device's own value,
    /// distinct from any flow the core estimates from the weight series.
    pub flow_g_per_s: Option<f32>,
    /// Scale-reported built-in-timer reading, milliseconds — `None` for scales
    /// that do not report a timer in their weight notification.
    pub timer_ms: Option<u32>,
    /// The scale's live beeper-volume setting `0..=5` — `None` for scales that
    /// do not echo their settings in the weight notification. Only the Bookoo
    /// reports this; it lets a settings control display the real value.
    pub volume: Option<u8>,
    /// The scale's live auto-standby timeout, in minutes — `None` for scales
    /// that do not echo their settings. Only the Bookoo reports this.
    pub standby_minutes: Option<u8>,
    /// The scale's live battery charge percentage — `None` for scales that do
    /// not report it. The Bookoo reports it in every weight notification (a
    /// documented byte; see [`bookoo::BookooPacket::battery_percent`]); a few
    /// others on a separate frame, carried forward.
    pub battery_percent: Option<u8>,
    /// Whether the scale's flow smoothing is on — `None` for scales that do
    /// not echo their settings. Only the Bookoo reports this; it lets a
    /// settings toggle reflect the real on/off state.
    pub flow_smoothing: Option<bool>,
    /// The scale's live auto-stop mode id — `None` for scales that do not echo
    /// their settings. Only a Bookoo Mini reports this (`0` = Flow-Stop, `1` =
    /// Cup-Removal), once its firmware is known; an Ultra's byte is fixed at
    /// `00`, so it reports `None`. It lets a settings selector reflect the real
    /// current mode. Kept as a raw mode id (not a bool) to match
    /// `set_scale_auto_stop`.
    pub auto_stop: Option<u8>,
}

/// The inclusive `[min, max]` bounds of a ranged scale setting.
///
/// A ranged setting (the beeper volume, the auto-standby timeout) carries its
/// real bounds rather than a bare "supported" flag, so the shell can render a
/// control over `[min, max]` directly — no normalization, no per-model
/// hardcoding. The step is implied `1`: every supported ranged setting takes a
/// whole-number value.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RangeCapability {
    /// The smallest value the setting accepts.
    pub min: u8,
    /// The largest value the setting accepts.
    pub max: u8,
}

/// One selectable display/behaviour mode a scale exposes.
///
/// A "first-class" scale (the Bookoo) lets the user switch the active display
/// mode; this descriptor carries each mode's wire `id` and a human-readable
/// `name`, so the shell renders one control per mode without per-model
/// hardcoding. The shell passes the `id` straight back to `set_scale_mode`.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ModeInfo {
    /// The mode's wire identifier — passed back unchanged to select this mode.
    pub id: u8,
    /// A human-readable name for the mode, suitable for a button label.
    pub name: String,
}

/// A setting of the scale's own that only some firmware has: the words for
/// its row, and its options. The shell draws it as one row.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ScaleSettingInfo {
    /// The row's title.
    pub title: String,
    /// The line under it.
    pub sub: String,
    /// The options, in display order.
    pub options: Vec<ModeInfo>,
}

/// The user's choice of a mode with a timer that a shot switches the scale to
/// (#1513). Crema keeps it (`CommonSettings::scale_timer_modes`), one per kind
/// of scale: the shell stores `setting`'s picked option id under `scale`, and
/// shows the first option when nothing is stored.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ShotTimerInfo {
    /// The kind of scale the choice is kept for.
    pub scale: String,
    /// The row's words and options.
    pub setting: ScaleSettingInfo,
}

/// A mode the dose scale shouldn't be in, and why.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ScaleModeWarning {
    /// The mode's id, as the `ScaleConfig` event's `active_mode`.
    pub mode: u8,
    /// One plain line to show while the scale is in it.
    pub text: String,
}

/// The auto-stop condition a scale reports for one of its
/// [`ScaleCapabilities::auto_stop_targets`].
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct AutoStopSetting {
    /// The target's id.
    pub target: u8,
    /// The condition's id, one of [`ScaleCapabilities::auto_stop_modes`].
    pub mode: u8,
}

/// One press of a button on the scale itself, decoded by
/// [`Scale::parse_button`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ButtonPress {
    /// Which button: `1` = circle / O, `2` = square / [] — the numbering
    /// both the Skale II and the Decent Scale use. No other value is
    /// returned: an unknown button is ignored at decode.
    pub button: u8,
    /// A long press. Only the Decent Scale reports one (its press code
    /// `2`); see [`ButtonLayout::long_press`].
    pub long: bool,
}

/// How a scale's own buttons are drawn: the Skale II's circle and square, or
/// the Decent Scale's O and [].
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ButtonKind {
    /// Skale II: button 1 is a circle, 2 a square.
    CircleSquare,
    /// Decent Scale: button 1 is an O, 2 a [].
    OSquare,
}

/// The scale has buttons whose presses reach Crema (`scale-buttons.md`).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ButtonLayout {
    /// How to draw them.
    pub kind: ButtonKind,
    /// A long press is told apart from a short one. `false` until the press
    /// code is verified on a real scale: the long-press rows stay hidden, and
    /// a decoded long press acts as a short one, as de1app (which ignores the
    /// press code) does.
    pub long_press: bool,
}

/// What a connected scale can do, beyond reporting a bare weight.
///
/// Crema is **capability-driven, never device-driven**: the app reads this
/// descriptor and conditionally enables features, so it never branches on a
/// concrete scale model. A plain weight-only scale has every field absent /
/// `false` / empty; a "first-class" scale (the Bookoo today) sets the
/// capabilities it supports.
///
/// Ranged settings carry their real `[min, max]` bounds as a
/// [`RangeCapability`] (`None` = the scale does not expose that setting), so
/// the shell renders a control over the actual range. Toggle settings stay a
/// plain `bool` — there is nothing to parameterize. The selectable display
/// modes are a `Vec<ModeInfo>` (empty = no mode support).
///
/// `#[non_exhaustive]`: more capabilities are added here as later slices land,
/// without breaking callers — a new field is purely additive.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct ScaleCapabilities {
    /// The scale reports its own native mass-flow rate in its weight
    /// notification (surfaced as `ScaleReading::flow_g_per_s`).
    pub reports_flow: bool,
    /// The scale reports its own built-in-timer reading in its weight
    /// notification (surfaced as `ScaleReading::timer_ms`).
    pub reports_timer: bool,
    /// The bounds of the scale's settable beeper volume — `None` when the
    /// scale's volume is not settable. `min` is the quietest step (`0` =
    /// silent), `max` the loudest.
    pub volume: Option<RangeCapability>,
    /// The bounds of the scale's auto-standby timeout, in minutes — `None`
    /// when the scale has no configurable auto-standby.
    pub standby: Option<RangeCapability>,
    /// The scale accepts a command to toggle flow smoothing.
    pub flow_smoothing: bool,
    /// The scale accepts a command to toggle anti-mistouch.
    pub anti_mistouch: bool,
    /// The scale accepts a command to select its auto-stop mode (the Bookoo's
    /// flow-stop / cup-removal setting; see [`auto_stop_modes`](Self::auto_stop_modes)). On a Bookoo this turns on only once
    /// the firmware has been reported, so the shell re-reads the capabilities
    /// when a `ScaleConfig` event carries the firmware.
    pub auto_stop: bool,
    /// The modes whose auto-stop condition is set separately — empty when the
    /// scale has one auto-stop setting (or none). A Bookoo Ultra on firmware
    /// 4+ lists Flow rate (`1`) and Ratio (`2`): the shell shows one selector per
    /// entry and sets it with `set_scale_auto_stop_for(target, mode)`. The
    /// scale doesn't echo these settings on every firmware, so the shell keeps
    /// what it last set until a `ScaleConfig` event's `auto_stop_for` says.
    #[cfg_attr(feature = "serde", serde(default))]
    pub auto_stop_targets: Vec<ModeInfo>,
    /// The auto-stop conditions the scale takes, in display order — the ids
    /// `set_scale_auto_stop` / `set_scale_auto_stop_for` accept (`0` = flow
    /// stops, `1` = cup removed, `2` = filter removed), each with a display
    /// `name`. Empty when [`auto_stop`](Self::auto_stop) is `false`. A Bookoo
    /// Mini or Ultra ≤ 3.1.2 takes flow stops and cup removed; an Ultra on
    /// firmware 4+ adds filter removed.
    #[cfg_attr(feature = "serde", serde(default))]
    pub auto_stop_modes: Vec<ModeInfo>,
    /// The selectable display/behaviour modes the scale exposes — empty when
    /// the scale has no switchable modes. Each entry carries the mode's wire
    /// `id` and a display `name`.
    pub modes: Vec<ModeInfo>,
    /// How the scale powers on — one option at a time, set with
    /// `set_scale_power_on(id)`; the `ScaleConfig` event's `power_on` says
    /// which. `None` when the scale has no such setting (a Bookoo Mini has it
    /// from firmware 1.5.1).
    #[cfg_attr(feature = "serde", serde(default))]
    pub power_on: Option<ScaleSettingInfo>,
    /// The modes the scale offers — each option on or off, set with
    /// `set_scale_mode_offered(id, on)`; the `ScaleConfig` event's
    /// `offered_modes` says which are on. At least one stays on: the shell
    /// doesn't let the last one be turned off, and the core refuses it. This
    /// doesn't select a mode. `None` when the scale has no such setting (a
    /// Bookoo Ultra has it from firmware 4.0.5).
    #[cfg_attr(feature = "serde", serde(default))]
    pub offered_modes: Option<ScaleSettingInfo>,
    /// The mode a shot switches the scale to so its own screen shows the shot
    /// time, or none. `None` when Crema can't switch it (a Bookoo Mini has it
    /// on any firmware, an Ultra from 4.0.5).
    #[cfg_attr(feature = "serde", serde(default))]
    pub shot_timer: Option<ShotTimerInfo>,
    /// One plain line on what a newer firmware adds to these settings and
    /// where to update, for a scale that hasn't got it.
    #[cfg_attr(feature = "serde", serde(default))]
    pub update_hint: Option<String>,
    /// The dose scale's: the line to show while it is in a mode that may zero
    /// the beans by itself. `None` on the cup scale.
    #[cfg_attr(feature = "serde", serde(default))]
    pub mode_warning: Option<ScaleModeWarning>,
    /// The dose scale's: the line under the "Avoid Auto when dosing" setting,
    /// for a scale Crema can switch out of its automatic mode. `None` for any
    /// other, and on the cup scale.
    #[cfg_attr(feature = "serde", serde(default))]
    pub avoid_auto: Option<String>,
    /// True when the scale's on-scale LCD is settable — drives the
    /// shell's "Enable on-scale LCD" toggle UI. Mirrors
    /// [`Scale::lcd_enable_command`] returning `Some`.
    pub can_lcd: bool,
    /// True when the scale accepts a host-driven power-off command.
    /// Mirrors [`Scale::power_off_command`] returning `Some`.
    pub can_power_off: bool,
    /// True when the scale accepts a beep command. Mirrors
    /// [`Scale::beep_command`] returning `Some`.
    pub can_beep: bool,
    /// True when the scale exposes an explicit "set unit to grams"
    /// command (Eureka, Solo, Difluid). Mirrors
    /// [`Scale::set_unit_grams_command`] returning `Some`.
    pub can_set_unit_grams: bool,
    /// True when the scale exposes a toggle-unit command (Hiroia).
    /// Mirrors [`Scale::toggle_unit_command`] returning `Some`.
    pub can_toggle_unit: bool,
    /// The scale's display reads in the user's weight unit, grams or ounces:
    /// drives the "Display unit" row. `false` for a scale Crema can only put
    /// in grams (Skale, Eureka, Solo, Difluid, Hiroia), where the choice would
    /// do nothing.
    pub can_choose_unit: bool,
    /// Recommended cadence (milliseconds) between heartbeat writes when
    /// the scale needs periodic keep-alives — `Some(2000)` for the
    /// Decent Scale (keeps its on-scale LCD awake), `None` for every
    /// scale that does not. Mirrors [`Scale::heartbeat_command`]
    /// returning `Some`, with the cadence now living next to the bytes
    /// so the shell no longer carries a parallel constant.
    pub heartbeat_interval_ms: Option<u32>,
    /// The scale's own buttons reach Crema, so a press can be mapped to an
    /// action — `None` when they don't. The Skale II always has them; a
    /// Decent Scale only once it has sent a `0xAA` button frame (an HDS clone
    /// may never send one), so the shell re-reads the capabilities on
    /// `ScaleButtonPressed`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub buttons: Option<ButtonLayout>,
}

impl ScaleCapabilities {
    /// What of these the dose scale shows and takes, for every model. It
    /// weighs beans, so what is about a shot goes: auto-stop, the shot timer,
    /// flow smoothing, and the scale's own timer and flow. The display
    /// commands go too: Crema sends the dose scale none. Beep and power off
    /// stay.
    #[must_use]
    pub fn on_dose_scale(self) -> Self {
        ScaleCapabilities {
            reports_flow: false,
            reports_timer: false,
            flow_smoothing: false,
            auto_stop: false,
            auto_stop_targets: Vec::new(),
            auto_stop_modes: Vec::new(),
            shot_timer: None,
            can_lcd: false,
            can_set_unit_grams: false,
            can_toggle_unit: false,
            can_choose_unit: false,
            ..self
        }
    }
}

/// A structured configuration update decoded from a scale's command
/// characteristic — the device-agnostic surface the orchestrator
/// consumes. Per-device parsers fold into this; the orchestrator
/// translates it into the shell-facing `Event::ScaleConfig`.
///
/// A new scale that exposes a fresh config event (e.g. battery percent
/// on a future scale) lands as a new variant here — the orchestrator's
/// match adds the case at that time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScaleConfigUpdate {
    /// Serial / firmware-info reply — fired in response to a
    /// [`Scale::query_serial_command`]. Bookoo's `0x0c` reply today;
    /// other scales may surface analogous info under the same variant.
    SerialInfo {
        /// The scale's firmware version, already formatted for display (e.g.
        /// `"1.4.1"`). The scale's own codec formats it at decode, so no
        /// scale-specific version encoding leaks past this boundary into the
        /// app or the shells.
        firmware: String,
        /// The scale's serial number, decoded to a display string.
        serial: String,
        /// Whether anti-mistouch protection is currently enabled.
        anti_mistouch: bool,
    },
    /// Configurable-settings reply — fired in response to a
    /// [`Scale::query_settings_command`]. Bookoo's `0x0e` reply today.
    Settings {
        /// The mode the scale is currently displaying (per [`ScaleCapabilities::modes`]).
        active_mode: u8,
        /// Bitmask of the currently enabled modes, as the scale sends it. A bit's
        /// number isn't always the mode's id (see [`bookoo::CommandResponse`]).
        enabled_modes: u8,
        /// The ids of the [`ScaleCapabilities::offered_modes`] that are on;
        /// `None` when the scale has no such setting.
        offered_modes: Option<Vec<u8>>,
    },
    /// How the scale powers on: an id of [`ScaleCapabilities::power_on`].
    PowerOn {
        /// The option's id.
        mode: u8,
    },
    /// The auto-stop condition of each target the scale reports one for.
    AutoStop {
        /// The conditions, in the targets' order.
        settings: Vec<AutoStopSetting>,
    },
}

/// A [`ScaleSettingInfo`], or `None` with no options.
fn setting_info<'a>(
    title: &str,
    sub: &str,
    options: impl Iterator<Item = (u8, &'a str)>,
) -> Option<ScaleSettingInfo> {
    let options: Vec<_> = options
        .map(|(id, name)| ModeInfo {
            id,
            name: name.to_owned(),
        })
        .collect();
    (!options.is_empty()).then(|| ScaleSettingInfo {
        title: title.to_owned(),
        sub: sub.to_owned(),
        options,
    })
}

/// The option of [`ShotTimerInfo`] that switches nothing. No mode with a timer
/// has this id: `0` is weight mode, or a Mini's flow rate.
const LEAVE_THE_MODE: (u8, &str) = (0, "Leave the mode alone");

/// A Bookoo's [`ScaleCapabilities::shot_timer`].
fn bookoo_shot_timer(state: &bookoo::BookooScale) -> Option<ShotTimerInfo> {
    let modes = state.firmware()?.shot_timer_modes();
    if modes.is_empty() {
        return None;
    }
    Some(ShotTimerInfo {
        scale: bookoo_kind(state)?.to_owned(),
        setting: setting_info(
            "Shot timer on the scale",
            "When a shot starts in a mode without a timer, Crema switches the scale to this one. \
             It stays there.",
            std::iter::once(LEAVE_THE_MODE).chain(modes),
        )?,
    })
}

/// The kind of scale a Bookoo's shot-timer choice is kept for.
fn bookoo_kind(state: &bookoo::BookooScale) -> Option<&'static str> {
    Some(match state.model()? {
        bookoo::BookooModel::Mini => "Bookoo Mini",
        bookoo::BookooModel::Ultra => "Bookoo Ultra",
    })
}

/// Decode a Bookoo's command response. The replies only newer firmware has
/// count only from a scale known to run it.
fn bookoo_config_update(state: &bookoo::BookooScale, data: &[u8]) -> Option<ScaleConfigUpdate> {
    match bookoo::parse_command_response(data)? {
        bookoo::CommandResponse::Serial {
            firmware_version,
            serial,
            anti_mistouch,
        } => Some(ScaleConfigUpdate::SerialInfo {
            // Format the Bookoo `u16` encoding to a display string HERE, in
            // the codec that owns the encoding — the app + shells only ever
            // see the formatted string.
            firmware: bookoo::format_firmware_version(firmware_version),
            serial,
            anti_mistouch,
        }),
        bookoo::CommandResponse::Settings {
            active_mode,
            enabled_modes,
        } => Some(ScaleConfigUpdate::Settings {
            active_mode,
            enabled_modes,
            offered_modes: state.offered_mode_ids(enabled_modes),
        }),
        bookoo::CommandResponse::PowerOn(press) => state
            .power_on_choices()
            .contains(&press)
            .then(|| ScaleConfigUpdate::PowerOn { mode: press.id() }),
        bookoo::CommandResponse::AutoStop { flow_rate, ratio } => {
            state
                .answers_auto_stop()
                .then(|| ScaleConfigUpdate::AutoStop {
                    settings: [
                        (bookoo::AutoStopTarget::Timing, flow_rate),
                        (bookoo::AutoStopTarget::Ratio, ratio),
                    ]
                    .into_iter()
                    .filter_map(|(target, mode)| {
                        Some(AutoStopSetting {
                            target: target.id(),
                            mode: mode?.id(),
                        })
                    })
                    .collect(),
                })
        }
    }
}

/// A timer command a scale may support.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerCommand {
    /// Start the timer.
    Start,
    /// Stop the timer.
    Stop,
    /// Reset the timer to zero.
    Reset,
}

/// What the core should do when a weight notification reveals the scale
/// is in a non-grams unit — see [`Scale::unit_recovery`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitRecovery {
    /// Queue `bytes` and drop the frame: the weight value is bogus in the
    /// scale's current unit (e.g. Hiroia in ounces reports ounce values).
    Drop {
        /// Wire bytes that nudge the scale back to grams.
        bytes: &'static [u8],
    },
    /// Queue `bytes` but keep parsing the frame: the numeric weight is
    /// still valid — only the scale's display unit is off (e.g. Difluid
    /// in ounces still streams grams on the weight characteristic).
    Continue {
        /// Wire bytes that nudge the scale back to grams.
        bytes: &'static [u8],
    },
}

/// A connected coffee scale: weight decoding plus command building, unified
/// across every protocol in this crate.
///
/// Construct one with [`Scale::identify`] (from a BLE scan name) or
/// [`Scale::from_label`]. The type is opaque — drive it through its methods.
/// It is not `Copy`: stateful scales (Acaia) carry a receive buffer.
#[derive(Debug)]
pub struct Scale {
    inner: Inner,
    /// Last battery percentage seen on any frame, carried forward so a scale
    /// that reports battery on a SEPARATE frame from weight — the Varia AKU
    /// (weight on cmd `0x01`, battery on cmd `0x85`) — still surfaces battery on
    /// every weight reading, mirroring reaprime storing `_batteryLevel` and
    /// re-attaching it to every snapshot. `None` until the first battery frame.
    last_battery_percent: Option<u8>,
}

/// Per-scale variant and any runtime state it needs.
#[derive(Debug)]
enum Inner {
    /// The Decent Scale carries a small stateful struct ([`DecentScale`])
    /// that tracks the rolling tare counter (each tare must carry a fresh
    /// counter byte) and the observed firmware version (diagnostic).
    Decent(DecentScale),
    Skale,
    Felicita,
    /// The Bookoo (Mini and Ultra) carries what its `ff12` replies have told
    /// Crema — the firmware, which gates several commands by model and
    /// version, and the active mode, which picks the tare frame.
    Bookoo(bookoo::BookooScale),
    AcaiaGen1(AcaiaDecoder),
    AcaiaPyxis(AcaiaDecoder),
    AtomheartEclair,
    EurekaPrecisa,
    SoloBarista,
    /// The DiFluid Microbalance — `ti` selects the Microbalance Ti, which
    /// speaks the same protocol on the same `AA01` characteristic but under
    /// service `0x00DD` instead of `0x00EE` (Decenza e8577ff2).
    Difluid {
        ti: bool,
    },
    /// The Smartchef has no BLE tare command. The variant carries a small
    /// stateful struct ([`SmartchefScale`]) that holds a software-tare
    /// offset (matches reaprime's `_weightAtTare`), applied to every
    /// reported weight.
    Smartchef(SmartchefScale),
    HiroiaJimmy,
    VariaAku,
    /// The Dot's frames can span notifications, and its unit button changes
    /// what a weight means.
    Timemore(TimemoreDecoder),
}

impl Scale {
    /// Identify a connected scale from its GATT services and advertised name,
    /// returning a ready-to-use [`Scale`], or `None` if nothing matches.
    ///
    /// A **distinctive** discovered service (one that belongs to exactly one
    /// scale) wins first: it separates the Acaia generations (gen-1 `1820` vs
    /// Pyxis `49535343…`) and recognises a device whose advertised name doesn't
    /// match the expected prefix (a rebrand, or mixed-case the name filter
    /// missed). The generic `0000fff0` service is shared (Decent / Eureka /
    /// Smartchef / Varia), so it never wins on service alone — those fall
    /// through to a case-insensitive advertised-name match. Pass an empty
    /// `discovered_services` for name-only identification.
    ///
    /// # Examples
    ///
    /// ```
    /// # use de1_scale::Scale;
    /// assert_eq!(Scale::identify("BOOKOO_SC1234", &[]).unwrap().label(), "Bookoo");
    /// assert!(Scale::identify("Some Phone", &[]).is_none());
    /// ```
    pub fn identify(advertised_name: &str, discovered_services: &[String]) -> Option<Scale> {
        let mut scale = Self::identify_model(advertised_name, discovered_services)?;
        // The service tells an Acaia's protocol, only the name its model.
        if let Inner::AcaiaGen1(decoder) | Inner::AcaiaPyxis(decoder) = &mut scale.inner {
            *decoder = AcaiaDecoder::for_name(advertised_name);
        }
        Some(scale)
    }

    fn identify_model(advertised_name: &str, discovered_services: &[String]) -> Option<Scale> {
        // 1. Distinctive-service match — authoritative when present.
        for entry in SCALE_SCAN {
            if let Some(scale) = Self::from_label(entry.label) {
                let service = scale.uuids().service;
                if Self::service_is_distinctive(service)
                    && discovered_services
                        .iter()
                        .any(|s| s.eq_ignore_ascii_case(service))
                {
                    return Some(scale);
                }
            }
        }
        // 2. Case-insensitive advertised-name prefix, first match wins in
        //    registry order (order is load-bearing for overlapping families).
        let name_upper = advertised_name.to_ascii_uppercase();
        SCALE_SCAN
            .iter()
            .find(|e| {
                e.prefixes
                    .iter()
                    .any(|p| name_upper.starts_with(&p.to_ascii_uppercase()))
            })
            .and_then(|e| Self::from_label(e.label))
    }

    /// Whether a GATT service UUID belongs to exactly one registry entry — the
    /// signal that a service match uniquely identifies a scale. The generic
    /// `0000fff0` is shared by four scales, so it is not distinctive.
    fn service_is_distinctive(service: &str) -> bool {
        SCALE_SCAN
            .iter()
            .filter_map(|e| Self::from_label(e.label))
            .filter(|s| s.uuids().service.eq_ignore_ascii_case(service))
            .count()
            == 1
    }

    /// The pre-connect BLE scan filter set across **all** supported scales —
    /// see [`ScaleScanUuids`]. Derived from the same [`SCALE_SCAN`] registry
    /// `identify` reads (name prefixes) and each variant's [`Scale::uuids`]
    /// (service UUIDs, deduplicated), so it stays generic + drift-free as
    /// scales are added. The shell scans with this, connects, then reads the
    /// connected scale's per-model characteristics from [`Scale::uuids`].
    #[must_use]
    pub fn scan_uuids() -> ScaleScanUuids {
        let mut service_uuids: Vec<&'static str> = Vec::new();
        let mut name_prefixes: Vec<&'static str> = Vec::new();
        for entry in SCALE_SCAN {
            name_prefixes.extend_from_slice(entry.prefixes);
            if let Some(scale) = Self::from_label(entry.label) {
                let uuids = scale.uuids();
                let battery = uuids.battery_read.map(|read| read.service);
                for service in std::iter::once(uuids.service).chain(battery) {
                    if !service_uuids.contains(&service) {
                        service_uuids.push(service);
                    }
                }
            }
        }
        ScaleScanUuids {
            service_uuids,
            name_prefixes,
        }
    }

    /// Sniff the first weight-notify packet to guess an advertised-name
    /// prefix for captures that pre-date the META prelude (where the
    /// connect-phase recorded the scale name). Returns a prefix that
    /// [`Scale::identify`] would consume, or `None` if no signature
    /// matches.
    ///
    /// Today only the Bookoo's `03 0b` weight-notify header is
    /// recognised — the documented signature in `bookoo::parse_packet`.
    /// Extend the signature table as more scales make it into Crema's
    /// replay fixtures. Returning `None` is non-fatal at the call site:
    /// the replay proceeds with no scale identified and an empty weight
    /// series.
    ///
    /// # Examples
    ///
    /// ```
    /// # use de1_scale::Scale;
    /// let bookoo_first = [0x03, 0x0b, 0x00, 0x00, 0x00];
    /// assert_eq!(Scale::guess_from_first_weight_packet(&bookoo_first), Some("BOOKOO_SC"));
    /// assert_eq!(Scale::guess_from_first_weight_packet(&[]), None);
    /// assert_eq!(Scale::guess_from_first_weight_packet(&[0xff, 0xff]), None);
    /// ```
    #[must_use]
    pub fn guess_from_first_weight_packet(bytes: &[u8]) -> Option<&'static str> {
        // Each codec owns its own weight-packet signature; the dispatcher only
        // asks. Only Bookoo has a recognisable fixed header today — the byte
        // magic lives in `bookoo`, not here.
        if bookoo::matches_weight_header(bytes) {
            return Some("BOOKOO_SC");
        }
        None
    }

    /// Reconstruct a scale from a [`label`](Self::label) string (the inverse of
    /// `label`, for persisting a chosen scale in settings). Returns a fresh
    /// instance with no accumulated state.
    pub fn from_label(label: &str) -> Option<Scale> {
        let inner = match label {
            "Decent Scale" => Inner::Decent(DecentScale::new()),
            "Skale II" => Inner::Skale,
            "Felicita Arc" => Inner::Felicita,
            "Bookoo" => Inner::Bookoo(bookoo::BookooScale::default()),
            "Acaia" => Inner::AcaiaGen1(AcaiaDecoder::new()),
            "Acaia Pyxis" => Inner::AcaiaPyxis(AcaiaDecoder::new()),
            "Atomheart Eclair" => Inner::AtomheartEclair,
            "Eureka Precisa" => Inner::EurekaPrecisa,
            "Solo Barista" => Inner::SoloBarista,
            "Difluid Microbalance" => Inner::Difluid { ti: false },
            "Difluid Microbalance Ti" => Inner::Difluid { ti: true },
            "Smartchef" => Inner::Smartchef(SmartchefScale::new()),
            "Hiroia Jimmy" => Inner::HiroiaJimmy,
            "Varia Aku" => Inner::VariaAku,
            "Timemore Dot" => Inner::Timemore(TimemoreDecoder::default()),
            _ => return None,
        };
        Some(Scale {
            inner,
            last_battery_percent: None,
        })
    }

    /// A stable, human-readable name for this scale — suitable for display and
    /// as a settings key (round-trips through [`from_label`](Self::from_label)).
    pub fn label(&self) -> &'static str {
        match &self.inner {
            Inner::Decent(_) => "Decent Scale",
            Inner::Skale => "Skale II",
            Inner::Felicita => "Felicita Arc",
            Inner::Bookoo(_) => "Bookoo",
            Inner::AcaiaGen1(_) => "Acaia",
            Inner::AcaiaPyxis(_) => "Acaia Pyxis",
            Inner::AtomheartEclair => "Atomheart Eclair",
            Inner::EurekaPrecisa => "Eureka Precisa",
            Inner::SoloBarista => "Solo Barista",
            Inner::Difluid { ti: false } => "Difluid Microbalance",
            Inner::Difluid { ti: true } => "Difluid Microbalance Ti",
            Inner::Smartchef(_) => "Smartchef",
            Inner::HiroiaJimmy => "Hiroia Jimmy",
            Inner::VariaAku => "Varia Aku",
            Inner::Timemore(_) => "Timemore Dot",
        }
    }

    /// [`label`](Self::label) for a log, with a Bookoo's model and firmware
    /// once it reported them ("Bookoo Ultra 4.0.5"). Never a serial number.
    #[must_use]
    pub fn log_label(&self) -> String {
        let firmware = match &self.inner {
            Inner::Bookoo(state) => state.firmware(),
            _ => None,
        };
        let Some(firmware) = firmware else {
            return self.label().to_owned();
        };
        let model = match firmware.model() {
            Some(bookoo::BookooModel::Mini) => " Mini",
            Some(bookoo::BookooModel::Ultra) => " Ultra",
            None => "",
        };
        let version = bookoo::format_firmware_version(firmware.0);
        format!("{}{model} {version}", self.label())
    }

    /// The scale's battery characteristic, for the two models decaid reads it
    /// from: the Skale II, again every 30 minutes, and the Eureka Precisa, once
    /// a link (`skale2_scale.dart`, `eureka_scale.dart` `_readBattery`).
    fn battery_read(&self) -> Option<ScaleBatteryRead> {
        let refresh_ms = match &self.inner {
            Inner::Skale => Some(SKALE_BATTERY_REFRESH_MS),
            Inner::EurekaPrecisa => None,
            _ => return None,
        };
        Some(ScaleBatteryRead {
            service: BATTERY_SERVICE_UUID,
            characteristic: BATTERY_LEVEL_UUID,
            refresh_ms,
        })
    }

    /// Take a value read from [`ScaleUuids::battery_read`]: one byte, percent
    /// (decaid's Skale check). It rides the later weight readings, like the
    /// Eclair's. Anything else, or a scale without the read, changes nothing.
    pub fn absorb_battery_read(&mut self, data: &[u8]) {
        if let (Some(_), &[percent @ 0..=100]) = (self.battery_read(), data) {
            self.last_battery_percent = Some(percent);
        }
    }

    /// The BLE service and characteristic UUIDs for this scale.
    pub fn uuids(&self) -> ScaleUuids {
        // Only the Bookoo's command characteristic (`ff12`) ALSO notifies — it
        // pushes the scale's serial / settings frames, decoded by
        // `parse_command_response`. Every other scale's `command_write` is
        // write-only (or the same characteristic as `weight_notify`), and its
        // command-channel notifications — even if the hardware sends any — are
        // never decoded, so the shell must not subscribe to it.
        let command_notifies = matches!(&self.inner, Inner::Bookoo(_) | Inner::AtomheartEclair);
        let command_notify_optional = matches!(&self.inner, Inner::AtomheartEclair);
        let (service, weight_notify, command_write) = match &self.inner {
            Inner::Decent(_) => (
                decent_scale::SERVICE_UUID,
                decent_scale::READ_NOTIFY_UUID,
                decent_scale::WRITE_UUID,
            ),
            Inner::Skale => (
                skale::SERVICE_UUID,
                skale::WEIGHT_NOTIFY_UUID,
                skale::COMMAND_UUID,
            ),
            Inner::Felicita => (
                felicita::SERVICE_UUID,
                felicita::NOTIFY_COMMAND_UUID,
                felicita::NOTIFY_COMMAND_UUID,
            ),
            Inner::Bookoo(_) => (
                bookoo::SERVICE_UUID,
                bookoo::NOTIFY_UUID,
                bookoo::COMMAND_UUID,
            ),
            Inner::AcaiaGen1(_) => (
                acaia::GEN1_SERVICE_UUID,
                acaia::GEN1_NOTIFY_COMMAND_UUID,
                acaia::GEN1_NOTIFY_COMMAND_UUID,
            ),
            Inner::AcaiaPyxis(_) => (
                acaia::PYXIS_SERVICE_UUID,
                acaia::PYXIS_STATUS_UUID,
                acaia::PYXIS_COMMAND_UUID,
            ),
            Inner::AtomheartEclair => (
                atomheart_eclair::SERVICE_UUID,
                atomheart_eclair::NOTIFY_UUID,
                atomheart_eclair::COMMAND_UUID,
            ),
            Inner::EurekaPrecisa | Inner::SoloBarista => (
                eureka_precisa::SERVICE_UUID,
                eureka_precisa::STATUS_UUID,
                eureka_precisa::COMMAND_UUID,
            ),
            Inner::Timemore(_) => (
                timemore::SERVICE_UUID,
                timemore::STATUS_UUID,
                timemore::COMMAND_UUID,
            ),
            Inner::Difluid { ti } => (
                if *ti {
                    difluid::SERVICE_UUID_TI
                } else {
                    difluid::SERVICE_UUID
                },
                difluid::NOTIFY_COMMAND_UUID,
                difluid::NOTIFY_COMMAND_UUID,
            ),
            Inner::Smartchef(_) => (
                smartchef::SERVICE_UUID,
                smartchef::STATUS_UUID,
                smartchef::COMMAND_UUID,
            ),
            Inner::HiroiaJimmy => (
                hiroia_jimmy::SERVICE_UUID,
                hiroia_jimmy::STATUS_UUID,
                hiroia_jimmy::COMMAND_UUID,
            ),
            Inner::VariaAku => (
                varia_aku::SERVICE_UUID,
                varia_aku::STATUS_UUID,
                varia_aku::COMMAND_UUID,
            ),
        };
        // Only the Skale II has an extra button characteristic (EF82) —
        // de1app subscribes to it too (bluetooth.tcl:221).
        let button_notify = match &self.inner {
            Inner::Skale => Some(skale::BUTTON_NOTIFY_UUID),
            _ => None,
        };
        // Gen-1/IPS Acaia, Timemore, Skale and the Eureka Precisa / Solo
        // Barista commands go WITHOUT response (see the field doc); Pyxis +
        // everything else take the default write. Eureka / Solo: reaprime
        // `eureka_scale.dart:114-121` and Decenza
        // `eurekaprecisascale.cpp:155-158` both write `FFF2` without
        // response (cohort review 2026-10-25, scales appendix F-05).
        let command_write_no_response = matches!(
            &self.inner,
            Inner::AcaiaGen1(_)
                | Inner::Timemore(_)
                | Inner::Skale
                | Inner::EurekaPrecisa
                | Inner::SoloBarista
        );
        ScaleUuids {
            service,
            weight_notify,
            command_write,
            command_notifies,
            command_notify_optional,
            button_notify,
            command_write_no_response,
            battery_read: self.battery_read(),
            mtu_request: matches!(&self.inner, Inner::AcaiaGen1(_) | Inner::AcaiaPyxis(_)),
        }
    }

    /// Record a Decent-Scale firmware-version observation (the byte
    /// extracted from a `0x0A` reply — see
    /// [`decent_scale::parse_command_response`]). No-op for every other
    /// scale.
    pub fn record_decent_scale_firmware_version(&mut self, version: DecentScaleFirmwareVersion) {
        if let Inner::Decent(state) = &mut self.inner {
            state.record_firmware_version(version);
        }
    }

    /// The currently-observed Decent-Scale firmware version, if any.
    /// `None` for a non-Decent scale or a Decent Scale whose firmware
    /// version has not yet been observed.
    pub fn decent_scale_firmware_version(&self) -> Option<DecentScaleFirmwareVersion> {
        match &self.inner {
            Inner::Decent(state) => state.firmware_version(),
            _ => None,
        }
    }

    /// What this scale can do beyond reporting a bare weight — see
    /// [`ScaleCapabilities`].
    ///
    /// The app drives feature gating off this descriptor rather than off the
    /// concrete scale model: Crema is capability-driven, never device-driven.
    /// Weight-only scales return [`ScaleCapabilities::default`] (all `false`);
    /// the Bookoo, a "first-class" scale, reports the capabilities it supports.
    ///
    /// The `can_lcd` / `can_power_off` / `can_beep` / `can_set_unit_grams` /
    /// `can_toggle_unit` flags + `heartbeat_interval_ms` mirror the
    /// corresponding `*_command` methods returning `Some` — populated
    /// here in a single place so a shell can gate UI without invoking
    /// each capability and catching the `Unsupported` error.
    pub fn capabilities(&self) -> ScaleCapabilities {
        // The Some-ness of each command method IS the capability flag; derive
        // here so the two surfaces can never drift. `_unit` is irrelevant for
        // the `_lcd` flag — the flag is about whether the capability exists,
        // not what bytes the unit picks.
        let can_lcd = self.lcd_enable_command(true).is_some();
        let can_power_off = self.power_off_command().is_some();
        let can_beep = self.beep_command().is_some();
        let can_set_unit_grams = self.set_unit_grams_command().is_some();
        let can_toggle_unit = self.toggle_unit_command().is_some();
        // Only the Decent's LCD-enable has a packet for each unit.
        let can_choose_unit = matches!(&self.inner, Inner::Decent(_));
        let heartbeat_interval_ms = match &self.inner {
            // u64 → u32 saturating; the constants are 2_000 / 3_000.
            Inner::Decent(_) => {
                Some(u32::try_from(decent_scale::HEARTBEAT_INTERVAL_MS).unwrap_or(u32::MAX))
            }
            Inner::AcaiaGen1(_) | Inner::AcaiaPyxis(_) => {
                Some(u32::try_from(acaia::HEARTBEAT_INTERVAL_MS).unwrap_or(u32::MAX))
            }
            Inner::Timemore(_) => {
                Some(u32::try_from(timemore::HEARTBEAT_INTERVAL_MS).unwrap_or(u32::MAX))
            }
            // Only once the firmware is known to take a keep-awake.
            Inner::Bookoo(state) => state
                .keep_awake_command()
                .map(|_| bookoo::KEEP_AWAKE_INTERVAL_MS),
            _ => None,
        };
        match &self.inner {
            // The Bookoo carries native flow and a built-in timer in its
            // weight notification, and exposes a settable beeper volume
            // (0 = silent), a configurable auto-standby timeout, flow
            // smoothing / anti-mistouch toggles, an auto-stop-mode setting
            // (once the firmware says which format it takes), and a Mini's
            // switchable display modes.
            Inner::Bookoo(state) => ScaleCapabilities {
                reports_flow: true,
                reports_timer: true,
                // The hardware accepts volume 0..=5, but levels 4-5 are not
                // perceptibly louder than 3 (confirmed against the official
                // app) — so the exposed range is deliberately clamped to 0..=3.
                volume: Some(RangeCapability { min: 0, max: 3 }),
                standby: Some(RangeCapability { min: 5, max: 30 }),
                flow_smoothing: true,
                anti_mistouch: true,
                auto_stop: !state
                    .auto_stop_writes(bookoo::AutoStopMode::FlowStop)
                    .is_empty(),
                auto_stop_targets: state
                    .auto_stop_targets()
                    .iter()
                    .map(|target| ModeInfo {
                        id: target.id(),
                        name: target.name().to_owned(),
                    })
                    .collect(),
                auto_stop_modes: state
                    .auto_stop_modes()
                    .iter()
                    .map(|mode| ModeInfo {
                        id: mode.id(),
                        name: mode.name().to_owned(),
                    })
                    .collect(),
                // The Mini's modes (captured `0x0E` / `03 0e` indices), one
                // more from V1.5.1. The Ultra's differ and Crema doesn't
                // switch them, so it gets no selector and no `0x0E`.
                modes: state
                    .modes()
                    .iter()
                    .map(|mode| ModeInfo {
                        id: mode.index(),
                        name: mode.name().to_owned(),
                    })
                    .collect(),
                power_on: setting_info(
                    "Power on",
                    "Which press of the scale's button turns it on.",
                    state.power_on_choices().iter().map(|p| (p.id(), p.name())),
                ),
                offered_modes: setting_info(
                    "Modes on the scale",
                    "Which modes the scale offers; at least one stays on. This doesn't pick a \
                     mode, but turning off the one in use moves the scale to another.",
                    state
                        .offered_mode_choices()
                        .iter()
                        .map(|m| (m.id(), m.name())),
                ),
                shot_timer: bookoo_shot_timer(state),
                update_hint: state.update_hint().map(str::to_owned),
                mode_warning: state
                    .self_zeroing_mode()
                    .map(|(mode, name)| ScaleModeWarning {
                        mode,
                        text: format!(
                            "In {name}, the scale may zero your beans. Use another mode for dosing."
                        ),
                    }),
                avoid_auto: state
                    .self_zeroing_mode()
                    .filter(|_| state.can_leave_auto())
                    .map(|(_, name)| {
                        format!(
                            "If the scale is in {name} when it connects as the dose scale, Crema \
                             switches it to another mode."
                        )
                    }),
                can_lcd,
                can_power_off,
                can_beep,
                can_set_unit_grams,
                can_toggle_unit,
                can_choose_unit,
                heartbeat_interval_ms,
                buttons: None,
            },
            // Every other supported scale is weight-only for the
            // first-class flags above (flow / volume / standby / smoothing /
            // anti-mistouch / auto-stop / modes), but each may still light up
            // one or more of the per-command flags derived above. The Eclair
            // reports its timer with the weight.
            Inner::Decent(_)
            | Inner::Skale
            | Inner::Felicita
            | Inner::AcaiaGen1(_)
            | Inner::AcaiaPyxis(_)
            | Inner::AtomheartEclair
            | Inner::EurekaPrecisa
            | Inner::SoloBarista
            | Inner::Difluid { .. }
            | Inner::Smartchef(_)
            | Inner::HiroiaJimmy
            | Inner::VariaAku
            | Inner::Timemore(_) => ScaleCapabilities {
                reports_timer: matches!(&self.inner, Inner::AtomheartEclair),
                can_lcd,
                can_power_off,
                can_beep,
                can_set_unit_grams,
                can_toggle_unit,
                can_choose_unit,
                heartbeat_interval_ms,
                buttons: self.button_layout(),
                ..ScaleCapabilities::default()
            },
        }
    }

    /// [`ScaleCapabilities::buttons`]: the Skale II always (decaid #715,
    /// de1app `bluetooth.tcl:3226-3241`); a Decent Scale once a `0xAA` frame
    /// has shown it sends presses. Long press stays off until verified on a
    /// real scale (`scale-buttons.md`).
    fn button_layout(&self) -> Option<ButtonLayout> {
        match &self.inner {
            Inner::Skale => Some(ButtonLayout {
                kind: ButtonKind::CircleSquare,
                long_press: false,
            }),
            Inner::Decent(state) if state.buttons_seen() => Some(ButtonLayout {
                kind: ButtonKind::OSquare,
                long_press: false,
            }),
            _ => None,
        }
    }

    /// The writes a scale needs the instant it connects, before any weight can
    /// flow — the core emits these on the post-subscribe connect handshake
    /// ([`crate::Scale`]'s owner calls them once after subscribing). The Difluid
    /// Microbalance streams nothing until its [`difluid::ENABLE_NOTIFICATIONS`]
    /// is written, then is forced to grams (mirrors reaprime
    /// `difluid_scale.dart:122-139` + de1app `bluetooth.tcl:1466-1469`). Empty
    /// for every other scale — they report on the weight-notify subscription
    /// alone.
    #[must_use]
    pub fn connect_writes(&self) -> Vec<&'static [u8]> {
        match &self.inner {
            Inner::Difluid { .. } => vec![
                &difluid::ENABLE_NOTIFICATIONS[..],
                &difluid::SET_UNIT_GRAMS[..],
            ],
            // The Acaia streams weight only after its ident + config
            // handshake (both de1app and Decenza acaiascale.cpp:164-277 send
            // them at connect; the constants existed here but were never
            // wired — the scale would sit silent).
            Inner::AcaiaGen1(_) | Inner::AcaiaPyxis(_) => {
                vec![&acaia::IDENT[..], &acaia::CONFIG[..]]
            }
            // Force grams at connect (Decenza eurekaprecisascale.cpp:109-112)
            // — a unit booted in oz otherwise streams oz-scaled weights, and
            // these scales have no unit_recovery fallback.
            Inner::EurekaPrecisa | Inner::SoloBarista => {
                vec![&eureka_precisa::SET_UNIT_GRAMS[..]]
            }
            // Decenza timemorescale.cpp `onNotificationsIssued` (26497932):
            // the weight is read as grams, so the unit first.
            Inner::Timemore(_) => vec![
                &timemore::SET_UNIT_GRAMS[..],
                &timemore::SET_MODE_STANDARD[..],
                &timemore::READ_BATTERY[..],
            ],
            _ => Vec::new(),
        }
    }

    /// The wire bytes that put the connected scale's on-scale LCD into
    /// "show weight" mode. `None` when the scale has no settable LCD,
    /// `Some(writes)` otherwise — each entry is one separate write the
    /// core should emit (Skale's enable sequence is 2–3 writes; Decent's
    /// is one).
    ///
    /// `grams` picks between byte variants where the scale's codec
    /// exposes both — Decent has separate `LCD_ENABLE_GRAMS` /
    /// `LCD_ENABLE_OUNCES` packets; Skale only sends the trailing
    /// `ENABLE_GRAMS` byte when grams is requested (no ounces-side
    /// variant exists). Take a bare bool here rather than the shell's
    /// `WeightUnit` enum so `de1-scale` doesn't have to depend on
    /// `de1-domain` (protocol layer stays free of domain types — see
    /// docs/25 naming conventions).
    #[must_use]
    pub fn lcd_enable_command(&self, grams: bool) -> Option<Vec<&'static [u8]>> {
        match &self.inner {
            Inner::Decent(_) => Some(vec![if grams {
                &decent_scale::LCD_ENABLE_GRAMS
            } else {
                &decent_scale::LCD_ENABLE_OUNCES
            }]),
            Inner::Skale => {
                let mut writes: Vec<&'static [u8]> =
                    vec![&[skale::CMD_SCREEN_ON], &[skale::CMD_DISPLAY_WEIGHT]];
                if grams {
                    writes.push(&[skale::CMD_ENABLE_GRAMS]);
                }
                Some(writes)
            }
            _ => None,
        }
    }

    /// The wire bytes that turn off the connected scale's on-scale LCD.
    /// `None` when the scale has no settable LCD.
    #[must_use]
    pub fn lcd_disable_command(&self) -> Option<Vec<&'static [u8]>> {
        match &self.inner {
            Inner::Decent(_) => Some(vec![&decent_scale::LCD_DISABLE]),
            Inner::Skale => Some(vec![&[skale::CMD_SCREEN_OFF]]),
            _ => None,
        }
    }

    /// The wire bytes that power-off the connected scale. `None` when
    /// the scale has no host-driven power-off. Used by both the
    /// explicit button-driven path and the optional sleep-on-DE1-sleep
    /// auto-policy.
    #[must_use]
    pub fn power_off_command(&self) -> Option<Vec<&'static [u8]>> {
        match &self.inner {
            Inner::Decent(_) => Some(vec![&decent_scale::POWER_OFF]),
            Inner::EurekaPrecisa | Inner::SoloBarista => Some(vec![&eureka_precisa::TURN_OFF]),
            // Version-gated: `0x15` on Mini >= V1.4.3 and Ultra >= V4.0.0,
            // `0x11` on Mini V1.4.2 only; nothing before the firmware is known.
            Inner::Bookoo(state) => state.shutdown_command().map(|cmd| vec![&cmd[..]]),
            _ => None,
        }
    }

    /// The wire bytes that fire a beep on the connected scale. `None`
    /// when the scale has no beep command.
    #[must_use]
    pub fn beep_command(&self) -> Option<Vec<&'static [u8]>> {
        match &self.inner {
            Inner::EurekaPrecisa | Inner::SoloBarista => Some(vec![&eureka_precisa::BEEP]),
            _ => None,
        }
    }

    /// The wire bytes that explicitly set the scale's display unit to
    /// grams. `None` when the scale has no set-to-grams command —
    /// either because it has no unit toggling at all (Decent, Skale —
    /// their unit lives in the LCD-enable bytes) or because it only
    /// exposes a toggle (Hiroia — see [`toggle_unit_command`](Self::toggle_unit_command)).
    #[must_use]
    pub fn set_unit_grams_command(&self) -> Option<Vec<&'static [u8]>> {
        match &self.inner {
            Inner::EurekaPrecisa | Inner::SoloBarista => {
                Some(vec![&eureka_precisa::SET_UNIT_GRAMS])
            }
            Inner::Difluid { .. } => Some(vec![&difluid::SET_UNIT_GRAMS]),
            _ => None,
        }
    }

    /// The wire bytes that toggle the scale's display unit (grams ↔
    /// ounces/ml). `None` when the scale has no toggle command — most
    /// scales prefer an explicit set (see
    /// [`set_unit_grams_command`](Self::set_unit_grams_command)).
    #[must_use]
    pub fn toggle_unit_command(&self) -> Option<Vec<&'static [u8]>> {
        match &self.inner {
            Inner::HiroiaJimmy => Some(vec![&hiroia_jimmy::TOGGLE_UNIT]),
            _ => None,
        }
    }

    /// The wire bytes for one keep-alive heartbeat. `None` when the
    /// scale's LCD doesn't need periodic refresh. The Decent Scale's
    /// LCD sleeps after a few seconds of host silence; the shell
    /// schedules the heartbeat clock.
    #[must_use]
    pub fn heartbeat_command(&self) -> Option<Vec<&'static [u8]>> {
        match &self.inner {
            Inner::Decent(_) => Some(vec![&decent_scale::HEARTBEAT]),
            // The Acaia stops streaming without a periodic keep-alive
            // (Decenza acaiascale.cpp:264-277 — 3 s cadence for the session).
            Inner::AcaiaGen1(_) | Inner::AcaiaPyxis(_) => Some(vec![&acaia::HEARTBEAT]),
            // Refreshes the battery level, as Decenza's `sendKeepAlive` does.
            Inner::Timemore(_) => Some(vec![&timemore::READ_BATTERY]),
            // The Bookoo's keep-awake resets its auto-off countdown, which a
            // connected session otherwise lets run out. Version-gated: `0x25`
            // on Mini >= V1.4.3 and Ultra >= V4.0.1, `0x12` on Mini V1.4.2
            // only; nothing before the firmware is known.
            Inner::Bookoo(state) => state.keep_awake_command().map(|cmd| vec![&cmd[..]]),
            _ => None,
        }
    }

    /// Whether the heartbeat only keeps the scale from auto-sleeping (the
    /// Bookoo's keep-awake), rather than keeping its stream or display alive.
    /// The core withholds such a heartbeat while the machine sleeps, so the
    /// scale's own auto-off still applies then.
    #[must_use]
    pub fn heartbeat_only_keeps_awake(&self) -> bool {
        matches!(self.inner, Inner::Bookoo(_))
    }

    /// The writes for one heartbeat tick: [`heartbeat_command`](Self::heartbeat_command),
    /// preceded for an Acaia by the ident + config handshake until the scale
    /// streams its first weight (at most
    /// [`acaia::MAX_HANDSHAKE_RESENDS`] times — see
    /// [`acaia::AcaiaDecoder::take_handshake_resend`]), and followed by the
    /// status request on a model that needs it for the unit
    /// ([`acaia::AcaiaDecoder::take_status_request`]). `None` when the scale
    /// has no heartbeat.
    #[must_use]
    pub fn heartbeat_writes(&mut self) -> Option<Vec<&'static [u8]>> {
        let mut writes = self.heartbeat_command()?;
        if let Inner::AcaiaGen1(decoder) | Inner::AcaiaPyxis(decoder) = &mut self.inner {
            if decoder.take_handshake_resend() {
                writes.splice(0..0, [&acaia::IDENT[..], &acaia::CONFIG[..]]);
            }
            if decoder.take_status_request() {
                writes.push(&acaia::STATUS_REQUEST);
            }
        }
        Some(writes)
    }

    /// Decode a press of a button on the scale itself. `None` for a frame
    /// that isn't a press, a press of an unknown button, a Decent frame whose
    /// XOR fails, and every scale without buttons.
    ///
    /// - **Skale II**, on its button characteristic
    ///   ([`ScaleUuids::button_notify`]): byte 0 is the button, `1` = circle,
    ///   `2` = square (de1app `bluetooth.tcl:3226-3241` reads the same byte;
    ///   Decenza `skalescale.cpp:143`; decaid #715). Never a long press.
    /// - **Decent Scale**, on its weight characteristic: a `0xAA` frame — see
    ///   [`DecentScale::parse_button`](decent_scale::DecentScale::parse_button).
    ///   Call [`is_button_frame`](Self::is_button_frame) first: such a frame
    ///   must never reach the weight parse.
    pub fn parse_button(&mut self, data: &[u8]) -> Option<ButtonPress> {
        match &mut self.inner {
            Inner::Skale => data
                .first()
                .copied()
                .filter(|button| matches!(button, 1 | 2))
                .map(|button| ButtonPress {
                    button,
                    long: false,
                }),
            Inner::Decent(state) => state.parse_button(data),
            _ => None,
        }
    }

    /// Whether a press on the scale lights its LCD, which Crema then turns
    /// off again while the DE1 sleeps: the Decent Scale (de1app
    /// `bluetooth.tcl:3141-3142`, `after 1000 decentscale_disable_lcd 0`).
    #[must_use]
    pub fn redisables_lcd_after_press(&self) -> bool {
        matches!(self.inner, Inner::Decent(_))
    }

    /// Whether a weight-characteristic notification is a button frame (the
    /// Decent Scale's `0xAA`), which [`parse_button`](Self::parse_button)
    /// takes and the weight parse never sees. `false` for every other scale,
    /// whose presses (if any) arrive on their own characteristic.
    #[must_use]
    pub fn is_button_frame(&self, data: &[u8]) -> bool {
        matches!(self.inner, Inner::Decent(_)) && decent_scale::is_button_frame(data)
    }

    /// The capability-driven sibling of [`parse_reading`](Self::parse_reading)
    /// for scales whose firmware needs a unit-mode nudge. Returns:
    ///
    ///  - `None` when the scale is in grams, has no settable unit, or
    ///    `data` isn't a recognised weight notification.
    ///  - `Some(Drop { bytes })` when the scale's current unit makes the
    ///    weight value itself bogus — caller queues the bytes and skips
    ///    `parse_reading`.
    ///  - `Some(Continue { bytes })` when the numeric weight is still
    ///    valid (only the display unit is off) — caller queues the bytes
    ///    and parses the frame normally.
    ///
    /// Replaces the previous per-device `is_hiroia_jimmy()` /
    /// `is_difluid()` branches in `handle_scale_weight`. A 13th scale
    /// needing unit recovery is a one-file addition here, not a fresh
    /// branch in `CremaCore`.
    #[must_use]
    pub fn unit_recovery(&self, data: &[u8]) -> Option<UnitRecovery> {
        match &self.inner {
            // Hiroia: mode-byte > 0x08 means non-grams. The reported weight
            // is in that unit (lb / oz / ml), so it must NOT reach the
            // shell — drop the frame after queueing the toggle. Mirrors
            // reaprime (`hiroia_scale.dart:131-139`).
            Inner::HiroiaJimmy if hiroia_jimmy::is_non_grams_mode(data) == Some(true) => {
                Some(UnitRecovery::Drop {
                    bytes: &hiroia_jimmy::TOGGLE_UNIT,
                })
            }
            // Difluid: byte [17] of a weight notification flags non-grams,
            // but the weight bytes themselves remain a valid gram reading —
            // only the on-device display unit lies. Queue the recovery and
            // keep parsing. Mirrors reaprime (`difluid_scale.dart:147-154`).
            Inner::Difluid { .. } if difluid::is_grams_unit(data) == Some(false) => {
                Some(UnitRecovery::Continue {
                    bytes: &difluid::SET_UNIT_GRAMS,
                })
            }
            // Timemore Dot: set to ounces by its own button. The decoder drops
            // its weights but has to see the frame that says grams again
            // (Decenza timemorescale.cpp `handleFrame`).
            Inner::Timemore(decoder) if decoder.in_ounces() => Some(UnitRecovery::Continue {
                bytes: &timemore::SET_UNIT_GRAMS,
            }),
            _ => None,
        }
    }

    /// The scale's sensor lag — the delay between coffee landing in the cup
    /// and the scale reporting the new weight. It is one term of the SAW
    /// (stop-at-weight) stop-early prediction.
    ///
    /// Values are from the legacy app (`device_scale.tcl`), itself derived
    /// from James Hoffmann's scale-latency measurements plus BLE delay.
    pub fn sensor_lag(&self) -> Duration {
        let ms: u64 = match &self.inner {
            Inner::HiroiaJimmy => 250,
            // Timemore Dot: de1app `device_scale.tcl:221` lists 0.50 s
            // (cohort review 2026-10-25, scales appendix F-13).
            Inner::Felicita | Inner::Bookoo(_) | Inner::AtomheartEclair | Inner::Timemore(_) => 500,
            // The legacy switch has no `acaiapyxis` arm (a Pyxis would hit the
            // 0.38 default); the Pyxis is physically an Acaia, so it shares the
            // Acaia sensor lag here — a deliberate correction of that gap.
            Inner::AcaiaGen1(_) | Inner::AcaiaPyxis(_) => 690,
            // Decent, Skale (both listed at 0.38 s) and the scales without a
            // dedicated entry take the legacy 380 ms default.
            Inner::Decent(_)
            | Inner::Skale
            | Inner::EurekaPrecisa
            | Inner::SoloBarista
            | Inner::Difluid { .. }
            | Inner::Smartchef(_)
            | Inner::VariaAku => 380,
        };
        Duration::from_millis(ms)
    }

    /// Decode a weight notification into grams.
    ///
    /// Takes `&mut self` because framed protocols (Acaia) buffer bytes across
    /// notifications; stateless scales ignore the mutability. Returns `None`
    /// if the bytes are not (yet) a complete weight reading.
    pub fn parse_weight(&mut self, data: &[u8]) -> Option<f32> {
        self.decode_weight(data).filter(|&w| is_plausible_weight(w))
    }

    /// The per-scale weight decode behind [`parse_weight`](Self::parse_weight),
    /// before the plausibility gate.
    fn decode_weight(&mut self, data: &[u8]) -> Option<f32> {
        match &mut self.inner {
            Inner::Decent(state) => state.parse_weight_frame(data).map(|f| f.weight_g),
            Inner::Skale => skale::parse_weight(data),
            Inner::Felicita => felicita::parse_weight(data),
            Inner::Bookoo(_) => bookoo::parse_weight(data),
            Inner::AcaiaGen1(decoder) | Inner::AcaiaPyxis(decoder) => decoder.push(data),
            Inner::AtomheartEclair => atomheart_eclair::parse_weight(data),
            Inner::EurekaPrecisa | Inner::SoloBarista => eureka_precisa::parse_weight(data),
            Inner::Difluid { .. } => difluid::parse_weight(data),
            Inner::Smartchef(state) => {
                // Smartchef firmware has no tare command; the user-visible
                // weight is `raw - software_offset`. Record every raw reading
                // so a subsequent `Scale::tare()` can capture it.
                let raw = smartchef::parse_weight(data)?;
                state.record_raw_weight(raw);
                Some(state.apply_offset(raw))
            }
            Inner::HiroiaJimmy => hiroia_jimmy::parse_weight(data),
            Inner::VariaAku => varia_aku::parse_weight(data),
            Inner::Timemore(decoder) => decoder.push(data),
        }
    }

    /// Decode a scale notification into a [`ScaleReading`].
    ///
    /// Like [`parse_weight`](Self::parse_weight) but also carries any extra
    /// fields the scale reports in the same notification — the Bookoo's native
    /// flow rate and built-in timer. For every other scale `flow_g_per_s` and
    /// `timer_ms` are `None`. Returns `None` if the bytes are not (yet) a
    /// complete reading.
    pub fn parse_reading(&mut self, data: &[u8]) -> Option<ScaleReading> {
        if let Inner::Bookoo(state) = &self.inner {
            // The Bookoo's 20-byte notification carries weight, native flow,
            // the built-in timer and its live settings in one packet.
            if let Some(packet) = bookoo::parse_packet(data) {
                if !is_plausible_weight(packet.weight_g) {
                    return None;
                }
                return Some(ScaleReading {
                    weight_g: packet.weight_g,
                    flow_g_per_s: Some(packet.flow_g_per_s),
                    timer_ms: Some(packet.timer_ms),
                    volume: Some(packet.volume),
                    standby_minutes: Some(packet.standby_minutes),
                    battery_percent: Some(packet.battery_percent),
                    flow_smoothing: Some(packet.flow_smoothing),
                    // Byte [18] is the live auto-stop setting only on a Mini;
                    // the Ultra doc fixes it at 00 whatever the setting.
                    auto_stop: state.reports_auto_stop().then_some(packet.auto_stop),
                });
            }
            // Not a valid weight frame; the weight-only path below rejects
            // it too.
        }
        // Pull a per-scale battery byte where the wire format carries one in
        // the same notification as weight. Computed before the weight decode
        // so the lookup doesn't borrow `self.inner` past `parse_weight`.
        let felicita_battery = matches!(&self.inner, Inner::Felicita)
            .then(|| felicita::parse_battery_percent(data))
            .flatten();
        // Atomheart Eclair onboard timer — reaprime parses this; legacy
        // drops it. See `atomheart_scale.dart:160-181`.
        let atomheart_timer_ms = matches!(&self.inner, Inner::AtomheartEclair)
            .then(|| atomheart_eclair::parse_timer(data))
            .flatten()
            .and_then(|d| u32::try_from(d.as_millis()).ok());
        // Varia AKU's notifications come in two shapes — weight (command
        // 0x01) and battery (command 0x85). The battery frame carries no
        // weight, so `parse_weight` returns `None`; the value is folded into
        // the carry-forward cache below so it re-attaches to the next weight.
        let varia_battery = matches!(&self.inner, Inner::VariaAku)
            .then(|| varia_aku::parse_battery_percent(data))
            .flatten();
        // Acaia's framed protocol carries battery on `msgType == 8` rather
        // than the weight frame, and the Timemore Dot in a frame of its own,
        // but their decoders read both off the same characteristic — query
        // the running value here.
        let decoder_battery = match &self.inner {
            Inner::AcaiaGen1(decoder) | Inner::AcaiaPyxis(decoder) => decoder.battery_percent(),
            Inner::Timemore(decoder) => decoder.battery_percent(),
            _ => None,
        };
        // Fold every per-frame battery source into one, cache it, and carry it
        // forward. The Varia AKU reports battery on a battery-ONLY frame (cmd
        // 0x85, no weight): without a cache that frame yields no reading and the
        // field never surfaces. Caching re-attaches it to the next weight frame
        // (reaprime does the same with `_batteryLevel`).
        let frame_battery = felicita_battery.or(varia_battery).or(decoder_battery);
        if frame_battery.is_some() {
            self.last_battery_percent = frame_battery;
        }
        let battery_percent = self.last_battery_percent;
        self.parse_weight(data).map(|weight_g| ScaleReading {
            weight_g,
            flow_g_per_s: None,
            timer_ms: atomheart_timer_ms,
            volume: None,
            standby_minutes: None,
            battery_percent,
            flow_smoothing: None,
            auto_stop: None,
        })
    }

    /// What a scale's own automatic timer did, for the diagnostics. Seen on a
    /// Bookoo Mini V1.5.1 in Auto too, though documented for the Ultra.
    #[must_use]
    pub fn own_timer_event(&self, data: &[u8]) -> Option<&'static str> {
        if !matches!(self.inner, Inner::Bookoo(_)) {
            return None;
        }
        Some(match bookoo::parse_auto_mode_event(data)? {
            bookoo::AutoModeEvent::Started => "started",
            bookoo::AutoModeEvent::Stopped => "stopped",
            bookoo::AutoModeEvent::Ready => "ready",
            bookoo::AutoModeEvent::ExitReady => "no longer ready",
            bookoo::AutoModeEvent::ExitDone => "cleared",
        })
    }

    /// Decode a notification from the scale's *command* characteristic
    /// into a device-agnostic [`ScaleConfigUpdate`].
    ///
    /// Some scales' command characteristic also has the NOTIFY property
    /// and the scale pushes structured responses back on it — the
    /// Bookoo answers a settings / serial query there. Only the Bookoo
    /// decodes such a frame today; every weight-only scale returns
    /// `None`, as does the Bookoo for a frame that is not a recognised
    /// command response. The return is intentionally generic so the
    /// orchestrator doesn't import the per-device type.
    pub fn parse_command_response(&self, data: &[u8]) -> Option<ScaleConfigUpdate> {
        match &self.inner {
            Inner::Bookoo(state) => bookoo_config_update(state, data),
            // No other supported scale models a command-channel response.
            Inner::Decent(_)
            | Inner::Skale
            | Inner::Felicita
            | Inner::AcaiaGen1(_)
            | Inner::AcaiaPyxis(_)
            | Inner::AtomheartEclair
            | Inner::EurekaPrecisa
            | Inner::SoloBarista
            | Inner::Difluid { .. }
            | Inner::Smartchef(_)
            | Inner::HiroiaJimmy
            | Inner::VariaAku
            | Inner::Timemore(_) => None,
        }
    }

    /// Absorb a notification from the scale's *command* characteristic into
    /// the scale's own state — the Atomheart Eclair's battery frame
    /// ([`atomheart_eclair::parse_battery`]), carried forward onto every later
    /// weight reading like the Varia AKU's (decaid re-attaches its
    /// `_batteryLevel` to every snapshot the same way), and the Bookoo's
    /// firmware and active mode ([`bookoo::BookooScale::absorb`]). A no-op for
    /// every other scale and for any frame that isn't recognised. Called on
    /// every command-channel notification, alongside
    /// [`parse_command_response`](Self::parse_command_response).
    pub fn absorb_command_notification(&mut self, data: &[u8]) {
        if matches!(self.inner, Inner::AtomheartEclair)
            && let Some(percent) = atomheart_eclair::parse_battery(data)
        {
            self.last_battery_percent = Some(percent);
        }
        // The Bookoo's serial reply carries the firmware that gates its
        // version-dependent commands; its settings reply, the Mini's active
        // mode; an Ultra's `03 0D` event, its automatic-submode phase.
        if let Inner::Bookoo(state) = &mut self.inner {
            state.absorb_frame(data);
        }
    }

    /// Decode a notification from the *Decent Scale's* read characteristic
    /// into a [`decent_scale::CommandResponse`].
    ///
    /// The Decent Scale notifies on a single characteristic for both
    /// weight packets and command replies; the `0x0A` (LCD / heartbeat)
    /// reply carries the battery and firmware-version bytes. This method
    /// returns the decoded reply when the frame is one of those replies,
    /// and `None` for a weight packet, a button packet, a tare-ack, or
    /// any non-Decent scale.
    ///
    /// The shell calls this on every notification *after* [`parse_reading`]
    /// returns `None`, so a weight notification still flows through
    /// `parse_reading` as before; only non-weight Decent frames reach
    /// this path.
    ///
    /// [`parse_reading`]: Self::parse_reading
    pub fn parse_decent_scale_command_response(
        &self,
        data: &[u8],
    ) -> Option<decent_scale::CommandResponse> {
        match &self.inner {
            Inner::Decent(_) => decent_scale::parse_command_response(data),
            _ => None,
        }
    }

    /// Inspect a frame that [`parse_reading`] couldn't decode and update
    /// any device-specific state it carries — snapping the Decent Scale's
    /// firmware version and battery from a `0x0A` LCD-ack frame, and a Bookoo
    /// Ultra's `03 0D` automatic-mode event.
    /// Returns silently for every scale that has nothing to absorb (most
    /// of them); the shell calls this once on every non-weight
    /// notification without having to name the device.
    ///
    /// Centralising the device-specific branch here keeps `de1-app`'s
    /// generic `handle_scale_weight` from destructuring
    /// `decent_scale::CommandResponse::LcdAck` — the shell stops naming
    /// Decent entirely.
    ///
    /// [`parse_reading`]: Self::parse_reading
    pub fn absorb_unmatched_frame(&mut self, data: &[u8]) {
        if let Inner::Decent(state) = &mut self.inner
            && let Some(response) = decent_scale::parse_command_response(data)
        {
            state.absorb_command_response(response);
            // The battery rides the later weight readings. Over 100 the scale
            // is on USB power and says no charge: decaid and Decenza read
            // 0xFF as charging and show 100, de1app shows 100 for anything
            // over it. Crema shows no percentage then.
            let decent_scale::CommandResponse::LcdAck { battery_raw, .. } = response;
            self.last_battery_percent = Some(battery_raw).filter(|&raw| raw <= 100);
        }
        // An Ultra's `03 0D` automatic-mode event: the doc doesn't say which
        // characteristic carries it, so the weight channel is read too.
        if let Inner::Bookoo(state) = &mut self.inner
            && let Some(event) = bookoo::parse_auto_mode_event(data)
        {
            state.absorb_auto_event(event);
        }
    }

    /// Build the command bytes that query the connected scale's current
    /// configurable settings — the response lands on the scale's command
    /// characteristic. `None` when the scale has no queryable settings
    /// surface (every weight-only scale). The orchestrator uses this to
    /// (a) issue a one-shot query on first connect and (b) re-sync after
    /// every config write.
    #[must_use]
    pub fn query_settings_command(&self) -> Option<Vec<u8>> {
        match &self.inner {
            Inner::Bookoo(_) => Some(bookoo::QUERY_SETTINGS.to_vec()),
            _ => None,
        }
    }

    /// Build the command bytes that query the settings only some firmware of
    /// the connected scale has: a Bookoo Mini's power-on press, a Bookoo
    /// Ultra's auto-stop. `None` for every other scale, and until a reply to
    /// [`query_serial_command`](Self::query_serial_command) has said the
    /// firmware has them.
    #[must_use]
    pub fn query_extra_settings_command(&self) -> Option<Vec<u8>> {
        match &self.inner {
            Inner::Bookoo(state) => state.extra_settings_query().map(|cmd| cmd.to_vec()),
            _ => None,
        }
    }

    /// Build the write that sets how the scale powers on (an id of
    /// [`ScaleCapabilities::power_on`]). `None` when the scale has no such
    /// setting or the id is unknown.
    #[must_use]
    pub fn set_power_on_command(&self, id: u8) -> Option<Vec<u8>> {
        match &self.inner {
            Inner::Bookoo(state) => {
                let press = bookoo::PowerOn::from_id(id)?;
                state.power_on_write(press).map(|cmd| cmd.to_vec())
            }
            _ => None,
        }
    }

    /// Build the write that has the scale offer one of its
    /// [`ScaleCapabilities::offered_modes`] or not, recorded as sent
    /// ([`bookoo::BookooScale::offered_mode_write`]). `None` when the scale
    /// has no such setting, hasn't said which modes it offers, or would be
    /// left with none.
    pub fn set_mode_offered_command(&mut self, id: u8, offered: bool) -> Option<Vec<u8>> {
        match &mut self.inner {
            Inner::Bookoo(state) => state
                .offered_mode_write(id, offered)
                .map(|cmd| cmd.to_vec()),
            _ => None,
        }
    }

    /// Build the command bytes that query the connected scale's serial /
    /// firmware info, including the anti-mistouch state. `None` when the
    /// scale has no such query — every weight-only scale. The orchestrator
    /// issues this once on connect.
    #[must_use]
    pub fn query_serial_command(&self) -> Option<Vec<u8>> {
        match &self.inner {
            Inner::Bookoo(_) => Some(bookoo::QUERY_SERIAL.to_vec()),
            _ => None,
        }
    }

    /// Build the command bytes that set the connected scale's beeper
    /// volume to `level`. `level` is clamped to the scale's
    /// [`ScaleCapabilities::volume`] range; the result is `None` when
    /// the scale exposes no settable volume.
    #[must_use]
    pub fn set_volume_command(&self, level: u8) -> Option<Vec<u8>> {
        let range = self.capabilities().volume?;
        let level = level.clamp(range.min, range.max);
        match &self.inner {
            Inner::Bookoo(_) => Some(bookoo::set_volume(level).to_vec()),
            _ => None,
        }
    }

    /// Build the command bytes that set the connected scale's
    /// auto-standby timeout to `minutes`. `minutes` is clamped to the
    /// scale's [`ScaleCapabilities::standby`] range; `None` when the
    /// scale has no configurable standby.
    #[must_use]
    pub fn set_standby_command(&self, minutes: u8) -> Option<Vec<u8>> {
        let range = self.capabilities().standby?;
        let minutes = minutes.clamp(range.min, range.max);
        match &self.inner {
            Inner::Bookoo(_) => Some(bookoo::set_standby_minutes(minutes).to_vec()),
            _ => None,
        }
    }

    /// Build the command bytes that toggle the connected scale's flow
    /// smoothing. `None` when the scale doesn't expose the setting
    /// ([`ScaleCapabilities::flow_smoothing`] is `false`).
    #[must_use]
    pub fn set_flow_smoothing_command(&self, enabled: bool) -> Option<Vec<u8>> {
        if !self.capabilities().flow_smoothing {
            return None;
        }
        match &self.inner {
            Inner::Bookoo(_) => Some(bookoo::set_flow_smoothing(enabled).to_vec()),
            _ => None,
        }
    }

    /// Build the command bytes that toggle the connected scale's
    /// anti-mistouch protection. `None` when the scale doesn't expose
    /// the setting ([`ScaleCapabilities::anti_mistouch`] is `false`).
    #[must_use]
    pub fn set_anti_mistouch_command(&self, enabled: bool) -> Option<Vec<u8>> {
        if !self.capabilities().anti_mistouch {
            return None;
        }
        match &self.inner {
            Inner::Bookoo(_) => Some(bookoo::set_anti_mistouch(enabled).to_vec()),
            _ => None,
        }
    }

    /// Build the ordered command sequence that switches the connected
    /// scale to the display mode identified by `mode_id` (the value
    /// from a [`ModeInfo::id`] entry on
    /// [`ScaleCapabilities::modes`]).
    ///
    /// Selecting a mode on a Bookoo Mini is one write per mode it has: the
    /// target mode is enabled first, then every other one is disabled, so an
    /// enabled mode always exists mid-sequence. The shell must perform the
    /// writes in the returned order. `None` when the scale has no switchable
    /// modes or `mode_id` matches none of them.
    #[must_use]
    pub fn select_mode_command(&self, mode_id: u8) -> Option<Vec<Vec<u8>>> {
        match &self.inner {
            Inner::Bookoo(state) => state
                .select_mode_writes(mode_id)
                .map(|writes| writes.iter().map(|cmd| cmd.to_vec()).collect()),
            _ => None,
        }
    }

    /// Build the ordered writes that set the connected scale's auto-stop
    /// mode (`0` = flow-stop, `1` = cup-removal, `2` = filter-removal). `None`
    /// when the scale exposes no auto-stop mode setting
    /// ([`ScaleCapabilities::auto_stop`] is `false` — on a Bookoo, until its
    /// firmware says which `0x0B` format it takes) or `mode_id` is not one of
    /// its [`ScaleCapabilities::auto_stop_modes`] (filter-removal on a Mini or
    /// an Ultra ≤ 3.1.2).
    ///
    /// A Bookoo Ultra on V4 takes one write per automatic submode (timing,
    /// then ratio); a Mini or an Ultra on V3, one.
    #[must_use]
    pub fn set_auto_stop_command(&self, mode_id: u8) -> Option<Vec<Vec<u8>>> {
        match &self.inner {
            Inner::Bookoo(state) => {
                let mode = bookoo::AutoStopMode::from_id(mode_id)?;
                let writes = state.auto_stop_writes(mode);
                (!writes.is_empty()).then(|| writes.iter().map(|cmd| cmd.to_vec()).collect())
            }
            _ => None,
        }
    }

    /// Build the write that sets the auto-stop mode (`0` = flow-stop, `1` =
    /// cup-removal, `2` = filter-removal) for one of [`ScaleCapabilities::auto_stop_targets`]
    /// (`target_id`). `None` when the scale sets auto-stop for no separate
    /// modes, or either id is unknown.
    #[must_use]
    pub fn set_auto_stop_for_command(&self, target_id: u8, mode_id: u8) -> Option<Vec<u8>> {
        match &self.inner {
            Inner::Bookoo(state) => {
                let target = bookoo::AutoStopTarget::from_id(target_id)?;
                let mode = bookoo::AutoStopMode::from_id(mode_id)?;
                state
                    .auto_stop_target_write(target, mode)
                    .map(|cmd| cmd.to_vec())
            }
            _ => None,
        }
    }

    /// Build the write that gives the scale the shot's dose, `dose_g`, for a
    /// scale that computes a brew ratio itself — a Bookoo Ultra on firmware
    /// that takes it ([`bookoo::BookooScale::powder_weight_write`]). `None`
    /// for every other scale, a dose out of the scale's range, and a dose this
    /// link was already sent (a new connection sends it again).
    pub fn dose_write(&mut self, dose_g: f32) -> Option<Vec<u8>> {
        match &mut self.inner {
            Inner::Bookoo(state) => state.powder_weight_write(dose_g).map(|cmd| cmd.to_vec()),
            _ => None,
        }
    }

    /// The writes for one logical tare: [`tare`](Self::tare)'s frame, sent
    /// twice to a Decent Scale that may drop commands (see
    /// [`DecentScale::drops_commands`](decent_scale::DecentScale::drops_commands);
    /// the copy is the same frame, so the tare counter advances once). A
    /// Bookoo's tare is one or two frames by model and phase, recorded as
    /// sent ([`bookoo::BookooScale::tare_frames`]). Empty when the scale has
    /// no tare write.
    pub fn tare_writes(&mut self) -> Vec<Vec<u8>> {
        if let Inner::Bookoo(state) = &mut self.inner {
            return state.tare_frames().iter().map(|f| f.to_vec()).collect();
        }
        let copies = self.command_copies();
        self.tare()
            .map_or_else(Vec::new, |frame| vec![frame; copies])
    }

    /// The writes to send, once, after a [`tare_writes`](Self::tare_writes)
    /// that did not zero the scale: a Bookoo Mini in Auto on V1.4.2 or later
    /// gets `0x07`, which tares the Auto *done* state its `0x01` was ignored
    /// in ([`bookoo::BookooScale::tare_fallback_frame`], #654). Empty for
    /// every other scale, mode and firmware.
    #[must_use]
    pub fn tare_fallback_writes(&self) -> Vec<Vec<u8>> {
        match &self.inner {
            Inner::Bookoo(state) => state
                .tare_fallback_frame()
                .map(|f| vec![f.to_vec()])
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    /// Whether the core should check that this scale's timer started after
    /// a start command (#654): a Bookoo whose timer is known to follow the
    /// commands ([`bookoo::BookooScale::timer_follows_commands`]). `false`
    /// for every other scale.
    #[must_use]
    pub fn checks_timer(&self) -> bool {
        match &self.inner {
            Inner::Bookoo(state) => state.timer_follows_commands(),
            _ => false,
        }
    }

    /// The query that reads the mode a shot's timer commands depend on, sent
    /// at the shot's start: a Bookoo's
    /// ([`bookoo::BookooScale::ask_timer_mode`]). `None` for every other
    /// scale.
    pub fn ask_timer_mode(&mut self) -> Option<Vec<u8>> {
        match &mut self.inner {
            Inner::Bookoo(state) => state.ask_timer_mode().map(|cmd| cmd.to_vec()),
            _ => None,
        }
    }

    /// The kind of scale a [`ShotTimerInfo`] choice is kept for; `None` until
    /// it is known, and for a scale without one.
    #[must_use]
    pub fn shot_timer_kind(&self) -> Option<&'static str> {
        match &self.inner {
            Inner::Bookoo(state) => bookoo_kind(state),
            _ => None,
        }
    }

    /// A shot's try to switch the scale to the mode with id `target` for its
    /// timer ([`bookoo::BookooScale::timer_switch`]). `None` unless `target`
    /// is a mode of the scale's [`ScaleCapabilities::shot_timer`].
    #[must_use]
    pub fn timer_switch(&self, target: u8) -> Option<bookoo::TimerSwitch> {
        match &self.inner {
            Inner::Bookoo(state) => state.timer_switch(target),
            _ => None,
        }
    }

    /// The writes of a [`timer_switch`](Self::timer_switch) go out: the
    /// scale's replies to them change no tare
    /// ([`bookoo::BookooScale::timer_switch_sent`]).
    pub fn timer_switch_sent(&mut self) {
        if let Inner::Bookoo(state) = &mut self.inner {
            state.timer_switch_sent();
        }
    }

    /// The shot is over: a question still open
    /// ([`ask_timer_mode`](Self::ask_timer_mode)) takes no later reply.
    pub fn stop_waiting_for_timer_mode(&mut self) {
        if let Inner::Bookoo(state) = &mut self.inner {
            state.stop_waiting_for_timer_mode();
        }
    }

    /// Whether the scale is known to ignore timer commands in the mode it is
    /// in: a Bookoo in weight mode, single weight (Mini) or ESP auto (Ultra)
    /// ([`bookoo::BookooScale::ignores_timer_commands`]).
    #[must_use]
    pub fn ignores_timer(&self) -> bool {
        match &self.inner {
            Inner::Bookoo(state) => state.ignores_timer_commands(),
            _ => false,
        }
    }

    /// The writes for one timer command: [`timer`](Self::timer)'s frame
    /// (twice for a Decent Scale that may drop commands, like
    /// [`tare_writes`](Self::tare_writes)). A Difluid stop is followed by the
    /// start/reset frame, as both de1app (`bluetooth.tcl:100-101`) and
    /// reaprime (`difluid_scale.dart:221-233`) do, so the on-scale timer is
    /// left reset rather than stopped (cohort review 2026-10-25, scales
    /// appendix F-12). A Bookoo reset is preceded by a stop: the scale
    /// ignores `0x06` while its timer runs (#654). Empty when the scale has
    /// no such command.
    #[must_use]
    pub fn timer_writes(&self, command: TimerCommand) -> Vec<Vec<u8>> {
        let Some(frame) = self.timer(command) else {
            return Vec::new();
        };
        let mut writes = Vec::new();
        if matches!(
            (&self.inner, command),
            (Inner::Bookoo(_), TimerCommand::Reset)
        ) {
            writes.push(bookoo::TIMER_STOP.to_vec());
        }
        writes.extend(std::iter::repeat_n(frame, self.command_copies()));
        if matches!(
            (&self.inner, command),
            (Inner::Difluid { .. }, TimerCommand::Stop)
        ) {
            writes.push(difluid::TIMER_RESET.to_vec());
        }
        writes
    }

    /// How many copies of a tare / timer frame to write — 2 for a Decent
    /// Scale that may drop commands (cohort review 2026-10-25, scales
    /// appendix F-03), 1 otherwise.
    fn command_copies(&self) -> usize {
        match &self.inner {
            Inner::Decent(state) if state.drops_commands() => 2,
            _ => 1,
        }
    }

    /// The Decent Scale's next tare counter byte; `None` for other scales.
    /// The core reads it after each tare to carry the counter across
    /// reconnects (scales appendix F-14).
    #[must_use]
    pub fn decent_tare_counter(&self) -> Option<u8> {
        match &self.inner {
            Inner::Decent(state) => Some(state.tare_counter()),
            _ => None,
        }
    }

    /// This is the dose scale: see [`bookoo::BookooScale::for_dose`]. No-op
    /// for every other scale.
    pub fn for_dose(&mut self) {
        if let Inner::Bookoo(state) = &mut self.inner {
            state.for_dose();
        }
    }

    /// The switch out of the dose scale's automatic mode — see
    /// [`bookoo::BookooScale::leave_auto`].
    pub fn leave_auto(&self, set: u8) -> Option<bookoo::TimerSwitch> {
        match &self.inner {
            Inner::Bookoo(state) => state.leave_auto(set),
            _ => None,
        }
    }

    /// The link dropped, and the same scale is expected back: what it was
    /// doing then is no longer known (a Bookoo Ultra's mode and automatic
    /// phase, an Acaia's or a Timemore's unit). What it is stays: firmware, the Mini's mode
    /// its tare fallback goes by, the Decent tare counter.
    pub fn link_lost(&mut self) {
        match &mut self.inner {
            Inner::Bookoo(state) => state.link_lost(),
            Inner::AcaiaGen1(decoder) | Inner::AcaiaPyxis(decoder) => decoder.link_lost(),
            Inner::Timemore(decoder) => decoder.link_lost(),
            _ => {}
        }
    }

    /// Continue a Decent Scale's tare counter from `counter`
    /// ([`DecentScale::set_tare_counter`](decent_scale::DecentScale::set_tare_counter)).
    /// No-op for every other scale.
    pub fn seed_decent_tare_counter(&mut self, counter: u8) {
        if let Inner::Decent(state) = &mut self.inner {
            state.set_tare_counter(counter);
        }
    }

    /// Build a tare command to write to the [command characteristic](ScaleUuids).
    /// Returns `None` if the scale tares purely client-side and there is no
    /// command to send (the Smartchef — see [`crate::smartchef::SmartchefScale`]).
    ///
    /// For the Smartchef this call updates the software-tare offset in place
    /// and returns `None`; the next `parse_weight` will report a near-zero
    /// reading without any BLE write. Every other scale returns the wire
    /// bytes the shell should write to [`ScaleUuids::command_write`].
    ///
    /// A Bookoo Ultra on a fresh automatic *done* tares with two frames; this
    /// returns the first without recording it as sent. Send a tare with
    /// [`tare_writes`](Self::tare_writes), as Crema does everywhere.
    pub fn tare(&mut self) -> Option<Vec<u8>> {
        Some(match &mut self.inner {
            Inner::Decent(state) => state.next_tare().to_vec(),
            Inner::Skale => vec![skale::CMD_TARE],
            Inner::Felicita => vec![felicita::TARE],
            // The first of the per-phase frames; `tare_writes` sends them
            // all — see `bookoo::BookooScale::tare_frames`.
            Inner::Bookoo(state) => state.tare_plan()[0].to_vec(),
            Inner::AcaiaGen1(_) | Inner::AcaiaPyxis(_) => acaia::TARE.to_vec(),
            Inner::AtomheartEclair => atomheart_eclair::TARE.to_vec(),
            Inner::EurekaPrecisa | Inner::SoloBarista => eureka_precisa::TARE.to_vec(),
            Inner::Difluid { .. } => difluid::TARE.to_vec(),
            Inner::Smartchef(state) => {
                // Smartchef firmware has no tare command — record the current
                // raw reading as the new offset and return `None` so the shell
                // skips the write step. The next notification's user-visible
                // weight will be `raw - offset`.
                state.tare();
                return None;
            }
            Inner::HiroiaJimmy => hiroia_jimmy::TARE.to_vec(),
            Inner::VariaAku => varia_aku::TARE.to_vec(),
            Inner::Timemore(_) => timemore::TARE.to_vec(),
        })
    }

    /// Build a timer command to write to the [command characteristic](ScaleUuids).
    /// Returns `None` if the scale has no software timer — the `Option` IS
    /// the capability, like every other `*_command` surface here.
    pub fn timer(&self, command: TimerCommand) -> Option<Vec<u8>> {
        use TimerCommand::{Reset, Start, Stop};
        Some(match &self.inner {
            Inner::Decent(_) => match command {
                Start => decent_scale::timer_start().to_vec(),
                Stop => decent_scale::timer_stop().to_vec(),
                Reset => decent_scale::timer_reset().to_vec(),
            },
            Inner::Skale => vec![match command {
                Start => skale::CMD_TIMER_START,
                Stop => skale::CMD_TIMER_STOP,
                Reset => skale::CMD_TIMER_RESET,
            }],
            Inner::Felicita => vec![match command {
                Start => felicita::TIMER_START,
                Stop => felicita::TIMER_STOP,
                Reset => felicita::TIMER_RESET,
            }],
            Inner::Bookoo(_) => match command {
                Start => bookoo::TIMER_START.to_vec(),
                Stop => bookoo::TIMER_STOP.to_vec(),
                Reset => bookoo::TIMER_RESET.to_vec(),
            },
            Inner::AtomheartEclair => match command {
                Start => atomheart_eclair::TIMER_START.to_vec(),
                Stop => atomheart_eclair::TIMER_STOP.to_vec(),
                // Dedicated reset opcode (de1app PR #349 via Decenza) — the
                // old tare fallback zeroed the weight as a side effect.
                Reset => atomheart_eclair::TIMER_RESET.to_vec(),
            },
            Inner::EurekaPrecisa | Inner::SoloBarista => match command {
                Start => eureka_precisa::TIMER_START.to_vec(),
                Stop => eureka_precisa::TIMER_STOP.to_vec(),
                Reset => eureka_precisa::TIMER_RESET.to_vec(),
            },
            Inner::Difluid { .. } => match command {
                Start => difluid::TIMER_START.to_vec(),
                Stop => difluid::TIMER_STOP.to_vec(),
                Reset => difluid::TIMER_RESET.to_vec(),
            },
            Inner::Timemore(_) => match command {
                Start => timemore::TIMER_START.to_vec(),
                Stop => timemore::TIMER_STOP.to_vec(),
                Reset => timemore::TIMER_RESET.to_vec(),
            },
            Inner::AcaiaGen1(_)
            | Inner::AcaiaPyxis(_)
            | Inner::Smartchef(_)
            | Inner::HiroiaJimmy
            | Inner::VariaAku => return None,
        })
    }

    /// Whether the connected scale is a Hiroia Jimmy.
    ///
    /// The Hiroia accepts a "toggle display unit" command not present on any
    /// other scale; the shell fires it from the weight-notification path
    /// when the scale's mode byte indicates a non-grams unit (matches
    /// reaprime's auto-recovery — `hiroia_scale.dart:131-139`).
    pub fn is_hiroia_jimmy(&self) -> bool {
        matches!(&self.inner, Inner::HiroiaJimmy)
    }

    /// Whether the connected scale is a Difluid Microbalance.
    ///
    /// The Difluid auto-corrects unit drift by re-sending `SET_UNIT_GRAMS`
    /// whenever a weight notification reports a non-grams unit
    /// (`difluid_scale.dart:147-154`). The shell fires the recovery from
    /// `CremaCore::on_notification`'s scale-weight path.
    pub fn is_difluid(&self) -> bool {
        matches!(&self.inner, Inner::Difluid { .. })
    }

    /// Whether the connected scale is a Smartchef.
    ///
    /// The Smartchef firmware has no BLE tare or timer command. The shell
    /// doesn't need to gate any reactive writes on this — the unified
    /// [`tare`](Self::tare) returns `None` and applies the software-tare
    /// offset on the codec side — but the capability check is exposed for
    /// symmetry with the other `is_*` helpers and for tests.
    pub fn is_smartchef(&self) -> bool {
        matches!(&self.inner, Inner::Smartchef(_))
    }

    /// Whether the connected scale is a Varia AKU (Pro / Mini / Plus / Micro).
    ///
    /// Exposed for symmetry; the Varia AKU has no reactive write surface
    /// today beyond what the unified [`tare`](Self::tare) covers.
    pub fn is_varia_aku(&self) -> bool {
        matches!(&self.inner, Inner::VariaAku)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_scales_from_scan_names() {
        // Name-only (no discovered services): case-insensitive prefix match.
        assert_eq!(
            Scale::identify("BOOKOO_SC1234", &[]).unwrap().label(),
            "Bookoo"
        );
        assert_eq!(
            Scale::identify("Decent Scale ABC", &[]).unwrap().label(),
            "Decent Scale"
        );
        assert_eq!(
            Scale::identify("PYXIS-9", &[]).unwrap().label(),
            "Acaia Pyxis"
        );
        assert_eq!(Scale::identify("ACAIA-X", &[]).unwrap().label(), "Acaia");
        // Case-insensitive: a mixed-case advertisement still matches the
        // (lowercase) `smartchef` registry prefix.
        assert_eq!(
            Scale::identify("SmartChef Scale", &[]).unwrap().label(),
            "Smartchef"
        );
    }

    #[test]
    fn a_distinctive_service_wins_over_a_mismatched_name() {
        // Acaia mixed-generation: the distinctive gen-1 service (1820) corrects
        // a Pyxis-looking name, and the Pyxis service (49535343…) corrects an
        // ACAIA name — the service is authoritative for the generation.
        let gen1 = [crate::acaia::GEN1_SERVICE_UUID.to_owned()];
        assert_eq!(Scale::identify("LUNAR-1", &gen1).unwrap().label(), "Acaia");
        let pyxis = [crate::acaia::PYXIS_SERVICE_UUID.to_owned()];
        assert_eq!(
            Scale::identify("ACAIA-X", &pyxis).unwrap().label(),
            "Acaia Pyxis"
        );
    }

    #[test]
    fn the_shared_fff0_service_defers_to_the_name() {
        // fff0 is shared by four scales, so it never wins on service alone —
        // the advertised name disambiguates (here Varia vs Decent).
        let fff0 = [crate::varia_aku::SERVICE_UUID.to_owned()];
        assert_eq!(
            Scale::identify("Varia AKU 1", &fff0).unwrap().label(),
            "Varia Aku"
        );
        assert_eq!(
            Scale::identify("Decent Scale X", &fff0).unwrap().label(),
            "Decent Scale"
        );
    }

    #[test]
    fn an_unknown_scan_name_is_not_identified() {
        assert!(Scale::identify("Random Phone", &[]).is_none());
    }

    #[test]
    fn scan_uuids_cover_every_identifiable_scale_generically() {
        let scan = Scale::scan_uuids();
        // No drift from `identify`: every advertised-name prefix in the scan
        // set actually identifies a scale (both read the SCALE_SCAN registry).
        for prefix in &scan.name_prefixes {
            assert!(
                Scale::identify(prefix, &[]).is_some(),
                "scan prefix {prefix:?} should identify a scale"
            );
        }
        // It's generic — not Bookoo-only: prefixes from several families are
        // present (Bookoo, Decent, Acaia, Felicita).
        for p in ["BOOKOO_SC", "Decent Scale", "PYXIS", "FELICITA"] {
            assert!(scan.name_prefixes.contains(&p), "missing prefix {p}");
        }
        // Service UUIDs are deduplicated: the four scales sharing `0000fff0`
        // (decent / eureka / smartchef / varia) collapse to one entry.
        let fff0 = "0000fff0-0000-1000-8000-00805f9b34fb";
        assert_eq!(
            scan.service_uuids.iter().filter(|u| **u == fff0).count(),
            1,
            "the shared fff0 service must appear once"
        );
        // The Bookoo service is present, and every UUID is a 128-bit dashed form.
        assert!(scan.service_uuids.contains(&crate::bookoo::SERVICE_UUID));
        for uuid in &scan.service_uuids {
            assert_eq!(uuid.len(), 36, "service uuid {uuid:?} should be 128-bit");
        }
    }

    #[test]
    fn write_without_response_table() {
        // Decenza b0c25e3e (Skale), acaiascale.cpp:279-295 (gen-1 Acaia),
        // timemorescale.cpp:165 (Timemore), eurekaprecisascale.cpp:155-158 and
        // reaprime eureka_scale.dart:114-121 (Eureka / Solo Barista, F-05).
        // Everything else writes with response.
        let no_response = [
            "Acaia",
            "Timemore Dot",
            "Skale II",
            "Eureka Precisa",
            "Solo Barista",
        ];
        for entry in SCALE_SCAN {
            let scale = Scale::from_label(entry.label).unwrap();
            assert_eq!(
                scale.uuids().command_write_no_response,
                no_response.contains(&entry.label),
                "{}",
                entry.label
            );
        }
    }

    /// Acaia protocol §2.3; the other scales connect as before.
    #[test]
    fn only_an_acaia_needs_an_mtu_request() {
        for entry in SCALE_SCAN {
            let scale = Scale::from_label(entry.label).unwrap();
            assert_eq!(
                scale.uuids().mtu_request,
                ["Acaia", "Acaia Pyxis"].contains(&entry.label),
                "{}",
                entry.label
            );
        }
    }

    #[test]
    fn eclair_scan_and_identify_use_only_the_de1app_service() {
        // decaid 5544ff39 "Eclair scan filter uses the current service UUID".
        let scan = Scale::scan_uuids();
        assert!(
            scan.service_uuids
                .contains(&"b905eaea-2e63-0e04-7582-7913f10d8f81")
        );
        assert!(
            !scan
                .service_uuids
                .iter()
                .any(|u| u.contains("6c7e-4f73-b43d-2cdfcab29570")),
            "the old reaprime Eclair set must be gone"
        );
        // The new service is distinctive: it identifies an Eclair whose name
        // doesn't match (upper-case, as Android reports it), and the old one
        // identifies nothing.
        let new = ["B905EAEA-2E63-0E04-7582-7913F10D8F81".to_owned()];
        assert_eq!(
            Scale::identify("Unknown", &new).unwrap().label(),
            "Atomheart Eclair"
        );
        let old = ["b905eaea-6c7e-4f73-b43d-2cdfcab29570".to_owned()];
        assert!(Scale::identify("Unknown", &old).is_none());
        assert_eq!(
            Scale::identify("ECLAIR-123", &[]).unwrap().label(),
            "Atomheart Eclair"
        );
    }

    #[test]
    fn eclair_subscribes_to_its_command_channel_best_effort() {
        let eclair = Scale::from_label("Atomheart Eclair").unwrap().uuids();
        assert_eq!(eclair.weight_notify, crate::atomheart_eclair::NOTIFY_UUID);
        assert_eq!(eclair.command_write, crate::atomheart_eclair::COMMAND_UUID);
        assert!(eclair.command_notifies);
        assert!(eclair.command_notify_optional);
        // The Bookoo's command subscription stays mandatory.
        let bookoo = Scale::from_label("Bookoo").unwrap().uuids();
        assert!(bookoo.command_notifies);
        assert!(!bookoo.command_notify_optional);
        // Write-only command characteristics are not subscribed at all.
        let decent = Scale::from_label("Decent Scale").unwrap().uuids();
        assert!(!decent.command_notifies);
        assert!(!decent.command_notify_optional);
    }

    #[test]
    fn eclair_battery_from_the_command_channel_rides_later_weights() {
        let mut eclair = Scale::from_label("Atomheart Eclair").unwrap();
        let weight = |mg: i32| {
            let b = mg.to_le_bytes();
            let mut f = [b'W', b[0], b[1], b[2], b[3], 0, 0, 0, 0, 0];
            f[9] = f[1..9].iter().fold(0u8, |a, &x| a ^ x);
            f
        };
        assert_eq!(
            eclair.parse_reading(&weight(1000)).unwrap().battery_percent,
            None
        );
        eclair.absorb_command_notification(&[0x42, 75, 75]);
        let reading = eclair.parse_reading(&weight(1500)).unwrap();
        assert_eq!(reading.weight_g, 1.5);
        assert_eq!(reading.battery_percent, Some(75));
        // A corrupt battery frame keeps the last good level (decaid).
        eclair.absorb_command_notification(&[0x42, 60, 0]);
        assert_eq!(
            eclair.parse_reading(&weight(2000)).unwrap().battery_percent,
            Some(75)
        );
        // Other scales ignore command-channel frames here.
        let mut bookoo = Scale::from_label("Bookoo").unwrap();
        bookoo.absorb_command_notification(&[0x42, 75, 75]);
        assert_eq!(bookoo.last_battery_percent, None);
    }

    #[test]
    fn difluid_ti_is_scanned_and_identified_by_name_and_service() {
        // Decenza e8577ff2: the Ti advertises 0x00DD and "MB Ti".
        let scan = Scale::scan_uuids();
        assert!(scan.service_uuids.contains(&difluid::SERVICE_UUID_TI));
        assert!(scan.service_uuids.contains(&difluid::SERVICE_UUID));
        assert!(scan.name_prefixes.contains(&"MB Ti"));
        for name in ["MB Ti 1234", "Microbalance Ti", "mb ti"] {
            assert_eq!(
                Scale::identify(name, &[]).unwrap().label(),
                "Difluid Microbalance Ti",
                "{name}"
            );
        }
        // The classic name still maps to the classic model…
        assert_eq!(
            Scale::identify("Microbalance-X", &[]).unwrap().label(),
            "Difluid Microbalance"
        );
        // …and the distinctive 0x00DD service corrects a classic-looking name.
        let ti_service = ["000000DD-0000-1000-8000-00805F9B34FB".to_owned()];
        assert_eq!(
            Scale::identify("Microbalance-X", &ti_service)
                .unwrap()
                .label(),
            "Difluid Microbalance Ti"
        );
        // Same characteristic and codec, Ti service.
        let ti = Scale::from_label("Difluid Microbalance Ti").unwrap();
        let uuids = ti.uuids();
        assert_eq!(uuids.service, difluid::SERVICE_UUID_TI);
        assert_eq!(uuids.weight_notify, difluid::NOTIFY_COMMAND_UUID);
        assert_eq!(uuids.command_write, difluid::NOTIFY_COMMAND_UUID);
        assert_eq!(ti.connect_writes().len(), 2);
        assert_eq!(
            Scale::from_label("Difluid Microbalance")
                .unwrap()
                .uuids()
                .service,
            difluid::SERVICE_UUID
        );
    }

    #[test]
    fn label_round_trips_through_from_label() {
        for name in [
            "BOOKOO_SC1",
            "Skale-9",
            "FELICITA-A",
            "smartchef-1",
            "ACAIA-1",
        ] {
            let label = Scale::identify(name, &[]).unwrap().label();
            assert_eq!(Scale::from_label(label).unwrap().label(), label);
        }
    }

    #[test]
    fn parse_weight_dispatches_to_the_right_codec() {
        let mut bookoo = Scale::from_label("Bookoo").unwrap();
        // A full 20-byte frame: 03 0b header, '+' sign, 0x0007D0 = 20.00 g,
        // trailing XOR.
        let mut packet = [0u8; 20];
        packet[..10].copy_from_slice(&[0x03, 0x0B, 0, 0, 0, 0, b'+', 0x00, 0x07, 0xD0]);
        packet[19] = packet[..19].iter().fold(0, |a, &b| a ^ b);
        assert_eq!(bookoo.parse_weight(&packet), Some(20.0));
    }

    #[test]
    fn parse_reading_carries_bookoo_native_flow_and_timer() {
        let mut bookoo = Scale::from_label("Bookoo").unwrap();
        // A real 20-byte capture: weight 492.60 g, flow raw 0x312F, timer 0.
        let packet: Vec<u8> = (0.."030b000000012b00c06c2b312f64009601000048".len())
            .step_by(2)
            .map(|i| {
                u8::from_str_radix(&"030b000000012b00c06c2b312f64009601000048"[i..i + 2], 16)
                    .unwrap()
            })
            .collect();
        let reading = bookoo.parse_reading(&packet).expect("20-byte packet");
        assert!((reading.weight_g - 492.60).abs() < 0.001);
        assert_eq!(reading.flow_g_per_s, Some(125.91));
        assert_eq!(reading.timer_ms, Some(0));
        // The same packet's [13-18] = 64 0096 01 00 00: live settings.
        assert_eq!(reading.volume, Some(1));
        assert_eq!(reading.standby_minutes, Some(15));
        assert_eq!(reading.battery_percent, Some(100));
        // [17] = 0x00 -> flow smoothing off.
        assert_eq!(reading.flow_smoothing, Some(false));
        // [18] means nothing until the firmware says this is a Mini.
        assert_eq!(reading.auto_stop, None);
        bookoo.absorb_command_notification(&bookoo_serial_frame(141));
        let reading = bookoo.parse_reading(&packet).expect("20-byte packet");
        // [18] = 0x00 -> auto-stop mode 0 (Flow-Stop).
        assert_eq!(reading.auto_stop, Some(0));
    }

    /// A Bookoo `03 0c` serial reply reporting firmware `fw`.
    fn bookoo_serial_frame(fw: u16) -> Vec<u8> {
        let mut frame = vec![0u8; 20];
        frame[0] = 0x03;
        frame[1] = 0x0C;
        frame[2..4].copy_from_slice(&fw.to_be_bytes());
        frame[4..18].copy_from_slice(b"SN2400d66a89e7");
        frame[19] = frame[..19].iter().fold(0, |a, &b| a ^ b);
        frame
    }

    /// A Bookoo `03 0e` settings reply reporting `active_mode`.
    fn bookoo_settings_frame(active_mode: u8) -> Vec<u8> {
        let mut frame = vec![0u8; 20];
        frame[0] = 0x03;
        frame[1] = 0x0E;
        frame[2] = active_mode;
        frame[3] = 1 << active_mode;
        frame[19] = frame[..19].iter().fold(0, |a, &b| a ^ b);
        frame
    }

    /// A Bookoo that has reported firmware `fw`.
    fn bookoo_on(fw: u16) -> Scale {
        let mut bookoo = Scale::from_label("Bookoo").unwrap();
        bookoo.absorb_command_notification(&bookoo_serial_frame(fw));
        bookoo
    }

    #[test]
    fn bookoo_auto_stop_modes_add_filter_removed_on_ultra_v4_only() {
        let ids = |scale: &Scale| -> Vec<(u8, String)> {
            scale
                .capabilities()
                .auto_stop_modes
                .into_iter()
                .map(|m| (m.id, m.name))
                .collect()
        };
        let two = vec![(0, "Flow stops".to_owned()), (1, "Cup removed".to_owned())];
        for fw in [141, 312] {
            let scale = bookoo_on(fw);
            assert_eq!(ids(&scale), two, "fw {fw}");
            // Filter removed has no V3 frame: refused.
            assert_eq!(scale.set_auto_stop_command(2), None, "fw {fw}");
        }
        assert_eq!(
            ids(&bookoo_on(403)),
            vec![
                (0, "Flow stops".to_owned()),
                (2, "Filter removed".to_owned()),
                (1, "Cup removed".to_owned()),
            ]
        );
        assert_eq!(
            bookoo_on(403).set_auto_stop_command(2),
            Some(vec![
                vec![0x03, 0x0A, 0x0B, 0x01, 0x01, 0x02],
                vec![0x03, 0x0A, 0x0B, 0x02, 0x01, 0x01],
            ])
        );
        let unknown = Scale::from_label("Bookoo").unwrap();
        assert!(ids(&unknown).is_empty());
        assert_eq!(unknown.set_auto_stop_command(2), None);
        assert!(ids(&Scale::from_label("Acaia Pyxis").unwrap()).is_empty());
    }

    #[test]
    fn only_a_bookoo_ultra_on_v3_2_4_or_later_is_sent_the_dose() {
        let mut unknown = Scale::from_label("Bookoo").unwrap();
        assert_eq!(unknown.dose_write(18.0), None, "firmware unknown");
        for fw in [141, 143, 312] {
            assert_eq!(bookoo_on(fw).dose_write(18.0), None, "fw {fw}");
        }
        let mut ultra = bookoo_on(324);
        assert_eq!(
            ultra.dose_write(18.0),
            Some(bookoo::set_powder_weight(180).to_vec())
        );
        assert_eq!(ultra.dose_write(18.0), None, "already sent");
        let mut acaia = Scale::from_label("Acaia Pyxis").unwrap();
        assert_eq!(acaia.dose_write(18.0), None);
    }

    #[test]
    fn the_log_label_names_a_bookoos_model_and_firmware() {
        assert_eq!(Scale::from_label("Bookoo").unwrap().log_label(), "Bookoo");
        assert_eq!(bookoo_on(141).log_label(), "Bookoo Mini 1.4.1");
        assert_eq!(bookoo_on(405).log_label(), "Bookoo Ultra 4.0.5");
        let felicita = Scale::from_label("Felicita Arc").unwrap();
        assert_eq!(felicita.log_label(), "Felicita Arc");
    }

    #[test]
    fn bookoo_auto_stop_writes_follow_the_firmware() {
        // Unknown firmware: no 0x0B at all, and no capability.
        let unknown = Scale::from_label("Bookoo").unwrap();
        assert!(!unknown.capabilities().auto_stop);
        assert_eq!(unknown.set_auto_stop_command(0), None);
        assert_eq!(unknown.set_auto_stop_command(1), None);
        // Mini V1.4.1 / Ultra V3.1.2: 0B <stop> 00.
        for fw in [141, 312] {
            let scale = bookoo_on(fw);
            assert!(scale.capabilities().auto_stop, "fw {fw}");
            assert_eq!(
                scale.set_auto_stop_command(0),
                Some(vec![vec![0x03, 0x0A, 0x0B, 0x00, 0x00, 0x02]]),
                "fw {fw}"
            );
            assert_eq!(
                scale.set_auto_stop_command(1),
                Some(vec![vec![0x03, 0x0A, 0x0B, 0x01, 0x00, 0x03]]),
                "fw {fw}"
            );
            assert_eq!(scale.set_auto_stop_command(2), None, "fw {fw}");
        }
        // Ultra V4.0.3: 0B <target> <stop>, timing then ratio.
        let v4 = bookoo_on(403);
        assert!(v4.capabilities().auto_stop);
        assert_eq!(
            v4.set_auto_stop_command(0),
            Some(vec![
                vec![0x03, 0x0A, 0x0B, 0x01, 0x00, 0x03],
                vec![0x03, 0x0A, 0x0B, 0x02, 0x00, 0x00],
            ])
        );
        assert_eq!(
            v4.set_auto_stop_command(1),
            Some(vec![
                vec![0x03, 0x0A, 0x0B, 0x01, 0x02, 0x01],
                vec![0x03, 0x0A, 0x0B, 0x02, 0x02, 0x02],
            ])
        );
        // Ultra beta V3.2.4: neither format is documented.
        let beta = bookoo_on(324);
        assert!(!beta.capabilities().auto_stop);
        assert_eq!(beta.set_auto_stop_command(0), None);
    }

    #[test]
    fn a_bookoo_ultra_has_no_mode_selector_and_per_target_auto_stop_on_v4() {
        for fw in [312, 403] {
            let ultra = bookoo_on(fw);
            assert!(ultra.capabilities().modes.is_empty(), "fw {fw}");
            // No 0x0E on an Ultra: Crema doesn't switch its modes.
            for id in 0..=5 {
                assert_eq!(ultra.select_mode_command(id), None, "fw {fw} mode {id}");
            }
        }
        let v4 = bookoo_on(403);
        assert_eq!(
            v4.capabilities().auto_stop_targets,
            vec![
                ModeInfo {
                    id: 1,
                    name: "Flow rate".to_owned()
                },
                ModeInfo {
                    id: 2,
                    name: "Ratio".to_owned()
                },
            ]
        );
        assert_eq!(
            v4.set_auto_stop_for_command(2, 1),
            Some(vec![0x03, 0x0A, 0x0B, 0x02, 0x02, 0x02])
        );
        assert_eq!(
            v4.set_auto_stop_for_command(1, 0),
            Some(vec![0x03, 0x0A, 0x0B, 0x01, 0x00, 0x03])
        );
        // Filter removed (id 2) is V4's third condition: 0B <target> 01.
        assert_eq!(
            v4.set_auto_stop_for_command(1, 2),
            Some(vec![0x03, 0x0A, 0x0B, 0x01, 0x01, 0x02])
        );
        assert_eq!(
            v4.set_auto_stop_for_command(2, 2),
            Some(vec![0x03, 0x0A, 0x0B, 0x02, 0x01, 0x01])
        );
        assert_eq!(v4.set_auto_stop_for_command(3, 0), None);
        assert_eq!(v4.set_auto_stop_for_command(1, 3), None);
        // One setting on V3 and the Mini: no per-target write.
        assert_eq!(bookoo_on(312).set_auto_stop_for_command(1, 0), None);
        assert_eq!(bookoo_on(143).set_auto_stop_for_command(1, 0), None);
        assert!(bookoo_on(143).select_mode_command(2).is_some());
    }

    #[test]
    fn a_bookoo_ultra_reads_auto_mode_events_on_either_characteristic() {
        let event = |e: u8| {
            let mut f = vec![0u8; 20];
            f[..3].copy_from_slice(&[0x03, 0x0D, e]);
            f[19] = f[..19].iter().fold(0, |a, &b| a ^ b);
            f
        };
        let tare = vec![0x03, 0x0A, 0x01, 0x00, 0x00, 0x08];
        let tare_and_start = vec![0x03, 0x0A, 0x07, 0x00, 0x00, 0x0E];
        let mut ultra = bookoo_on(403);
        // On the command characteristic: done -> 07 then 01.
        ultra.absorb_command_notification(&event(0));
        assert_eq!(
            ultra.tare_writes(),
            vec![tare_and_start.clone(), tare.clone()]
        );
        // On the weight characteristic (not a weight frame): done again,
        // then exit done.
        assert_eq!(ultra.parse_reading(&event(0)), None);
        ultra.absorb_unmatched_frame(&event(0));
        ultra.absorb_unmatched_frame(&event(4));
        assert_eq!(ultra.tare_writes(), vec![tare.clone()]);
        // No fallback on an Ultra.
        assert!(ultra.tare_fallback_writes().is_empty());
        // Index 2 is ratio on an Ultra, not the Mini's Auto.
        ultra.absorb_command_notification(&bookoo_settings_frame(2));
        assert_eq!(ultra.tare_writes(), vec![tare]);
    }

    #[test]
    fn bookoo_ultra_does_not_report_byte_18_as_the_auto_stop_setting() {
        // [18] = 0x01 in this frame; an Ultra's byte is fixed at 00 in the
        // doc, so it is never shown as the live setting.
        let hex = "030b000000012b0000002b000264012c03000140";
        let packet: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        for fw in [312, 403] {
            let reading = bookoo_on(fw).parse_reading(&packet).expect("a reading");
            assert_eq!(reading.auto_stop, None, "fw {fw}");
        }
    }

    #[test]
    fn bookoo_reading_carries_the_flow_sign() {
        // Flow 0x01A4 = 4.20 g/s with a '-' sign byte at [10].
        let mut packet: Vec<u8> = vec![
            0x03, 0x0B, 0, 0, 0, 0x01, b'+', 0x00, 0x07, 0xD0, b'-', 0x01, 0xA4, 0x64, 0x00, 0x96,
            0x01, 0x00, 0x00, 0x00,
        ];
        packet[19] = packet[..19].iter().fold(0, |a, &b| a ^ b);
        let reading = Scale::from_label("Bookoo")
            .unwrap()
            .parse_reading(&packet)
            .expect("a reading");
        assert_eq!(reading.flow_g_per_s, Some(-4.2));
    }

    #[test]
    fn bookoo_mini_in_auto_tares_with_tare_and_falls_back_to_tare_and_start() {
        let tare = vec![0x03, 0x0A, 0x01, 0x00, 0x00, 0x08];
        let tare_and_start = vec![0x03, 0x0A, 0x07, 0x00, 0x00, 0x0E];
        let mut bookoo = bookoo_on(143);
        assert_eq!(bookoo.tare_writes(), vec![tare.clone()]);
        assert!(bookoo.tare_fallback_writes().is_empty());
        bookoo.absorb_command_notification(&bookoo_settings_frame(2));
        assert_eq!(bookoo.tare_writes(), vec![tare.clone()]);
        assert_eq!(bookoo.tare(), Some(tare.clone()));
        assert_eq!(bookoo.tare_fallback_writes(), vec![tare_and_start]);
        bookoo.absorb_command_notification(&bookoo_settings_frame(1));
        assert_eq!(bookoo.tare_writes(), vec![tare]);
        assert!(bookoo.tare_fallback_writes().is_empty());
        // Every other scale: no fallback.
        assert!(
            Scale::from_label("Decent Scale")
                .unwrap()
                .tare_fallback_writes()
                .is_empty()
        );
    }

    #[test]
    fn a_bookoo_reset_stops_the_timer_first() {
        let stop = vec![0x03, 0x0A, 0x05, 0x00, 0x00, 0x0C];
        let reset = vec![0x03, 0x0A, 0x06, 0x00, 0x00, 0x0F];
        let start = vec![0x03, 0x0A, 0x04, 0x00, 0x00, 0x0D];
        for fw in [None, Some(143), Some(403)] {
            let bookoo = fw.map_or_else(|| Scale::from_label("Bookoo").unwrap(), bookoo_on);
            assert_eq!(
                bookoo.timer_writes(TimerCommand::Reset),
                vec![stop.clone(), reset.clone()],
                "fw {fw:?}"
            );
            assert_eq!(
                bookoo.timer_writes(TimerCommand::Start),
                vec![start.clone()]
            );
            assert_eq!(bookoo.timer_writes(TimerCommand::Stop), vec![stop.clone()]);
        }
        // Another scale's reset is the reset alone.
        let felicita = Scale::from_label("Felicita Arc").unwrap();
        assert_eq!(
            felicita.timer_writes(TimerCommand::Reset),
            vec![felicita.timer(TimerCommand::Reset).unwrap()]
        );
    }

    #[test]
    fn only_a_bookoo_whose_timer_follows_commands_is_checked() {
        assert!(bookoo_on(403).checks_timer());
        let mut mini = bookoo_on(143);
        assert!(!mini.checks_timer(), "mode unknown");
        mini.absorb_command_notification(&bookoo_settings_frame(1));
        assert!(mini.checks_timer(), "Timer mode");
        mini.absorb_command_notification(&bookoo_settings_frame(2));
        assert!(!mini.checks_timer(), "Auto mode");
        assert!(!Scale::from_label("Felicita Arc").unwrap().checks_timer());
    }

    #[test]
    fn bookoo_keep_awake_and_power_off_follow_the_firmware() {
        let keep = [0x03, 0x0A, 0x25, 0x00, 0x00, 0x2C];
        let off = [0x03, 0x0A, 0x15, 0x00, 0x00, 0x1C];
        // Unknown firmware: neither, and no heartbeat clock.
        let unknown = Scale::from_label("Bookoo").unwrap();
        assert_eq!(unknown.heartbeat_command(), None);
        assert_eq!(unknown.power_off_command(), None);
        assert_eq!(unknown.capabilities().heartbeat_interval_ms, None);
        assert!(!unknown.capabilities().can_power_off);
        // Mini V1.4.1: neither.
        let old = bookoo_on(141);
        assert_eq!(old.heartbeat_command(), None);
        assert_eq!(old.power_off_command(), None);
        // Mini V1.4.2: 12 / 11 only.
        let v142 = bookoo_on(142);
        assert_eq!(
            v142.heartbeat_command(),
            Some(vec![&[0x03, 0x0A, 0x12, 0x00, 0x00, 0x1B][..]])
        );
        assert_eq!(
            v142.power_off_command(),
            Some(vec![&[0x03, 0x0A, 0x11, 0x00, 0x00, 0x18][..]])
        );
        // Mini V1.4.3 and Ultra V4.0.1: 25 / 15, on a one-minute clock.
        for fw in [143, 401] {
            let scale = bookoo_on(fw);
            assert_eq!(scale.heartbeat_command(), Some(vec![&keep[..]]), "fw {fw}");
            assert_eq!(scale.power_off_command(), Some(vec![&off[..]]), "fw {fw}");
            let caps = scale.capabilities();
            assert_eq!(caps.heartbeat_interval_ms, Some(60_000), "fw {fw}");
            assert!(caps.can_power_off, "fw {fw}");
        }
        // Ultra V4.0.0: shutdown, no keep-awake.
        let v400 = bookoo_on(400);
        assert_eq!(v400.heartbeat_command(), None);
        assert_eq!(v400.capabilities().heartbeat_interval_ms, None);
        assert_eq!(v400.power_off_command(), Some(vec![&off[..]]));
        // Ultra V3.1.2: neither.
        let v3 = bookoo_on(312);
        assert_eq!(v3.heartbeat_command(), None);
        assert_eq!(v3.power_off_command(), None);
        assert!(v3.heartbeat_only_keeps_awake());
        assert!(
            !Scale::from_label("Decent Scale")
                .unwrap()
                .heartbeat_only_keeps_awake()
        );
    }

    #[test]
    fn parse_reading_carries_bookoo_live_settings_from_a_real_capture() {
        let mut bookoo = Scale::from_label("Bookoo").unwrap();
        // Real capture packet: [16] volume 3, [14-15] 0x012C -> 30 min standby.
        let hex = "030b000000012b0000002b000264012c03000140";
        let packet: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let reading = bookoo.parse_reading(&packet).expect("20-byte packet");
        assert_eq!(reading.volume, Some(3));
        assert_eq!(reading.standby_minutes, Some(30));
        assert_eq!(reading.battery_percent, Some(100));
        assert_eq!(reading.flow_smoothing, Some(false));
        // [18] is shown only once the firmware says this is a Mini.
        assert_eq!(reading.auto_stop, None);
        bookoo.absorb_command_notification(&bookoo_serial_frame(141));
        let reading = bookoo.parse_reading(&packet).expect("20-byte packet");
        // [18] = 0x01 -> auto-stop mode 1 (Cup-Removal).
        assert_eq!(reading.auto_stop, Some(1));
    }

    #[test]
    fn parse_reading_carries_bookoo_flow_smoothing_on_from_a_real_capture() {
        let mut bookoo = Scale::from_label("Bookoo").unwrap();
        // Real capture packet recorded after set_flow_smoothing(true):
        // [17] = 0x01 -> flow smoothing on.
        let hex = "030b000000012b0000002b000064012c03010143";
        let packet: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let reading = bookoo.parse_reading(&packet).expect("20-byte packet");
        assert_eq!(reading.flow_smoothing, Some(true));
    }

    #[test]
    fn parse_reading_leaves_flow_and_timer_none_for_a_weight_only_scale() {
        let mut decent = Scale::from_label("Decent Scale").unwrap();
        // Decent weight frame: type byte 0xCE, weight 0x07D0 = 2000 -> 200.0 g.
        let frame = [0x03, 0xCE, 0x07, 0xD0, 0x00, 0x00, 0x1A];
        let reading = decent.parse_reading(&frame).expect("a weight packet");
        assert_eq!(reading.weight_g, 200.0);
        assert_eq!(reading.flow_g_per_s, None);
        assert_eq!(reading.timer_ms, None);
        // A weight-only scale reports no live settings.
        assert_eq!(reading.volume, None);
        assert_eq!(reading.standby_minutes, None);
        assert_eq!(reading.battery_percent, None);
        assert_eq!(reading.flow_smoothing, None);
        assert_eq!(reading.auto_stop, None);
    }

    #[test]
    fn bookoo_parses_a_command_channel_serial_response() {
        let bookoo = Scale::from_label("Bookoo").unwrap();
        // A real 03 0c serial response: anti-mistouch on.
        let hex = "030c008d534e32343030643636613839653701ce";
        let frame: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        assert_eq!(
            bookoo.parse_command_response(&frame),
            Some(ScaleConfigUpdate::SerialInfo {
                firmware: "1.4.1".to_owned(),
                serial: "SN2400d66a89e7".to_owned(),
                anti_mistouch: true,
            })
        );
    }

    #[test]
    fn a_weight_only_scale_parses_no_command_channel_response() {
        let decent = Scale::from_label("Decent Scale").unwrap();
        // The same 03 0e settings frame the Bookoo decodes — a weight-only
        // scale models no command channel, so it returns None.
        let hex = "030e02040000000000000000000000000000000b";
        let frame: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        assert_eq!(decent.parse_command_response(&frame), None);
    }

    #[test]
    fn parse_weight_reassembles_an_acaia_frame_across_notifications() {
        let mut acaia = Scale::from_label("Acaia Pyxis").unwrap();
        let frame = [0xEF, 0xDD, 12, 6, 5, 180, 0, 0, 0, 1, 0];
        assert_eq!(acaia.parse_weight(&frame[..4]), None);
        assert_eq!(acaia.parse_weight(&frame[4..]), Some(18.0));
    }

    #[test]
    fn decent_tare_rolls_its_counter_per_tare() {
        // decaid scale.dart:551-556 / de1app tare_counter_incr: each tare
        // carries a fresh counter byte, so the scale can't dedupe it.
        let mut decent = Scale::from_label("Decent Scale").unwrap();
        let first = decent.tare().unwrap();
        let second = decent.tare().unwrap();
        assert_eq!(first, decent_scale::tare(0).to_vec());
        assert_eq!(second, decent_scale::tare(1).to_vec());
    }

    #[test]
    fn decent_v12_frame_decodes_and_records_the_firmware() {
        let mut decent = Scale::from_label("Decent Scale").unwrap();
        let frame = [0x03, 0xCE, 0x01, 0xF4, 0x01, 0x02, 0x03, 0x00, 0x00, 0x38];
        assert_eq!(decent.parse_weight(&frame), Some(50.0));
        assert_eq!(
            decent.decent_scale_firmware_version(),
            Some(DecentScaleFirmwareVersion::V1_2)
        );
    }

    #[test]
    fn smartchef_tare_is_software_only_and_returns_no_wire_bytes() {
        // The Smartchef has no BLE tare command; tare is software-side via
        // the offset on `SmartchefScale`. `Scale::tare()` returns `None` to
        // signal "no wire write needed" — the user still gets a tared
        // reading on the next notification. No timer either.
        let mut smartchef = Scale::from_label("Smartchef").unwrap();
        assert_eq!(smartchef.tare(), None);
        assert_eq!(smartchef.timer(TimerCommand::Start), None);
    }

    #[test]
    fn smartchef_software_tare_zeroes_the_next_reading() {
        // Push a raw 18.0 g reading, tare, push the same raw weight — the
        // user-visible weight after tare should be ~0.
        let mut smartchef = Scale::from_label("Smartchef").unwrap();
        let frame = [0u8, 0, 0, 0, 0, 0x00, 0xB4]; // raw 18.0 g
        assert_eq!(smartchef.parse_weight(&frame), Some(18.0));
        // Tare captures the most recent raw reading as the offset.
        assert_eq!(smartchef.tare(), None);
        // The same raw reading now decodes as zero.
        assert_eq!(smartchef.parse_weight(&frame), Some(0.0));
    }

    #[test]
    fn unit_recovery_is_none_for_a_scale_without_settable_units() {
        let bookoo = Scale::from_label("Bookoo").unwrap();
        // Even a properly-formed Bookoo weight notification carries no
        // unit signal, so the recovery surface is silent.
        assert_eq!(bookoo.unit_recovery(&[0x03, 0x0b, 0x00, 0x00, 0x00]), None);
    }

    #[test]
    fn unit_recovery_drops_the_frame_for_a_hiroia_in_non_grams() {
        let hiroia = Scale::from_label("Hiroia Jimmy").unwrap();
        // Mode-byte > 0x08 → non-grams. The reading is in ounces / lb /
        // ml; the toggle must be queued and the frame dropped.
        let mut packet = [0u8; 16];
        packet[0] = 0x09;
        match hiroia.unit_recovery(&packet) {
            Some(UnitRecovery::Drop { bytes }) => assert_eq!(bytes, &hiroia_jimmy::TOGGLE_UNIT),
            other => panic!("expected Drop, got {other:?}"),
        }
    }

    #[test]
    fn unit_recovery_is_none_for_a_hiroia_already_in_grams() {
        let hiroia = Scale::from_label("Hiroia Jimmy").unwrap();
        let mut packet = [0u8; 16];
        packet[0] = 0x01; // a grams-mode byte
        assert_eq!(hiroia.unit_recovery(&packet), None);
    }

    #[test]
    fn unit_recovery_continues_for_a_difluid_in_non_grams() {
        let difluid = Scale::from_label("Difluid Microbalance").unwrap();
        // Byte [17] non-zero → display unit is off, but the weight bytes
        // are still in grams. Queue + keep parsing.
        let mut packet = [0u8; 19];
        packet[..4].copy_from_slice(&[0xDF, 0xDF, 0x03, 0x00]);
        packet[17] = 0x01;
        match difluid.unit_recovery(&packet) {
            Some(UnitRecovery::Continue { bytes }) => {
                assert_eq!(bytes, &difluid::SET_UNIT_GRAMS)
            }
            other => panic!("expected Continue, got {other:?}"),
        }
    }

    #[test]
    fn varia_battery_frame_carries_forward_to_the_next_weight() {
        let mut scale = Scale::from_label("Varia Aku").unwrap();
        // A battery-only frame (cmd 0x85, 78%) yields no reading but caches it.
        assert!(scale.parse_reading(&[0x00, 0x85, 0x01, 78, 0x00]).is_none());
        // The next weight frame (cmd 0x01, 18.0 g) surfaces the cached battery —
        // without the cache the field would stay None (separate frame shapes).
        let reading = scale
            .parse_reading(&[0x00, 0x01, 0x03, 0x00, 0x07, 0x08, 0x00])
            .expect("weight reading");
        assert_eq!(reading.weight_g, 18.0);
        assert_eq!(reading.battery_percent, Some(78));
    }

    #[test]
    fn difluid_connect_writes_enable_then_force_grams() {
        let scale = Scale::from_label("Difluid Microbalance").unwrap();
        assert_eq!(
            scale.connect_writes(),
            vec![
                &difluid::ENABLE_NOTIFICATIONS[..],
                &difluid::SET_UNIT_GRAMS[..]
            ]
        );
        // Every other scale reports on the weight subscription alone.
        assert!(
            Scale::from_label("Bookoo")
                .unwrap()
                .connect_writes()
                .is_empty()
        );
    }

    #[test]
    fn unit_recovery_is_silent_for_a_decent_scale() {
        // Decent Scale doesn't carry a unit byte the core polices — this
        // surface must stay None so a stray `0x0A` LCD-ack frame doesn't
        // get misclassified.
        let decent = Scale::from_label("Decent Scale").unwrap();
        assert_eq!(decent.unit_recovery(&[0x0a; 7]), None);
    }

    #[test]
    fn bookoo_reports_first_class_capabilities() {
        let bookoo = Scale::from_label("Bookoo").unwrap();
        let caps = bookoo.capabilities();
        assert!(caps.reports_flow);
        assert!(caps.reports_timer);
        assert_eq!(caps.volume, Some(RangeCapability { min: 0, max: 3 }));
        assert_eq!(caps.standby, Some(RangeCapability { min: 5, max: 30 }));
        assert!(caps.flow_smoothing);
        assert!(caps.anti_mistouch);
        // Auto-stop waits for the firmware, which says which format it takes,
        // and so do the modes, which only a Mini's index describes.
        assert!(!caps.auto_stop);
        assert!(caps.modes.is_empty());
        assert!(caps.auto_stop_targets.is_empty());
        let caps = bookoo_on(141).capabilities();
        assert!(caps.auto_stop);
        assert!(caps.auto_stop_targets.is_empty());
        assert_eq!(
            caps.modes,
            vec![
                ModeInfo {
                    id: 0,
                    name: "Flow Rate".to_owned()
                },
                ModeInfo {
                    id: 1,
                    name: "Timer".to_owned()
                },
                ModeInfo {
                    id: 2,
                    name: "Auto".to_owned()
                },
            ]
        );
    }

    #[test]
    fn a_mini_from_1_5_1_offers_single_weight_mode() {
        let modes = |fw| {
            bookoo_on(fw)
                .capabilities()
                .modes
                .into_iter()
                .map(|mode| (mode.id, mode.name))
                .collect::<Vec<_>>()
        };
        let named = |list: &[(u8, &str)]| {
            list.iter()
                .map(|(id, name)| (*id, (*name).to_owned()))
                .collect::<Vec<_>>()
        };
        let older = [(0, "Flow Rate"), (1, "Timer"), (2, "Auto")];
        assert_eq!(modes(150), named(&older));
        let newer = [older[0], older[1], older[2], (5, "Single weight")];
        assert_eq!(modes(151), named(&newer));
        // Each one offered can be picked.
        for (id, _) in newer {
            let writes = bookoo_on(151).select_mode_command(id);
            assert_eq!(writes.map(|w| w.len()), Some(4), "id {id}");
        }
        assert_eq!(bookoo_on(150).select_mode_command(5), None);
    }

    #[test]
    fn weight_only_scales_report_no_capabilities() {
        // Every non-Bookoo scale is weight-only for this slice.
        // First-class capabilities (flow / volume / standby / smoothing /
        // anti_mistouch / auto_stop / modes) are Bookoo-only, the timer also
        // the Eclair's;
        // the per-command capability flags (can_lcd / can_power_off / …)
        // legitimately fire for the scales that expose those bytes — see
        // `each_per_command_capability_flag_mirrors_its_command_method`.
        for label in [
            "Decent Scale",
            "Skale II",
            "Felicita Arc",
            "Acaia",
            "Acaia Pyxis",
            "Atomheart Eclair",
            "Eureka Precisa",
            "Solo Barista",
            "Difluid Microbalance",
            "Smartchef",
            "Hiroia Jimmy",
            "Varia Aku",
        ] {
            let caps = Scale::from_label(label).unwrap().capabilities();
            assert!(!caps.reports_flow, "{label} reports_flow");
            assert_eq!(
                caps.reports_timer,
                label == "Atomheart Eclair",
                "{label} reports_timer"
            );
            assert_eq!(caps.volume, None, "{label} volume");
            assert_eq!(caps.standby, None, "{label} standby");
            assert!(!caps.flow_smoothing, "{label} flow_smoothing");
            assert!(!caps.anti_mistouch, "{label} anti_mistouch");
            assert!(!caps.auto_stop, "{label} auto_stop");
            assert!(caps.modes.is_empty(), "{label} modes");
        }
    }

    /// Which rows and buttons each other model gets, as the brew scale and as
    /// the dose scale (X105): timer, display unit, beep, power off.
    #[test]
    fn each_models_options_fit_its_role() {
        for (label, cup, dose) in [
            ("Decent Scale", [false, true, false, true], [false, true]),
            ("Skale II", [false; 4], [false; 2]),
            ("Felicita Arc", [false; 4], [false; 2]),
            ("Acaia", [false; 4], [false; 2]),
            ("Acaia Pyxis", [false; 4], [false; 2]),
            ("Atomheart Eclair", [true, false, false, false], [false; 2]),
            ("Eureka Precisa", [false, false, true, true], [true; 2]),
            ("Solo Barista", [false, false, true, true], [true; 2]),
            ("Difluid Microbalance", [false; 4], [false; 2]),
            ("Difluid Microbalance Ti", [false; 4], [false; 2]),
            ("Smartchef", [false; 4], [false; 2]),
            ("Hiroia Jimmy", [false; 4], [false; 2]),
            ("Varia Aku", [false; 4], [false; 2]),
            ("Timemore Dot", [false; 4], [false; 2]),
        ] {
            let shown = |c: &ScaleCapabilities| {
                [
                    c.reports_timer,
                    c.can_choose_unit,
                    c.can_beep,
                    c.can_power_off,
                ]
            };
            let caps = Scale::from_label(label).unwrap().capabilities();
            assert_eq!(shown(&caps), cup, "{label}, brew");
            let buttons = caps.buttons;
            let caps = caps.on_dose_scale();
            assert_eq!(
                shown(&caps),
                [false, false, dose[0], dose[1]],
                "{label}, dose"
            );
            assert_eq!(caps.buttons, buttons, "{label}: its buttons stay");
        }
    }

    #[test]
    fn each_per_command_capability_flag_mirrors_its_command_method() {
        // The flag fields on ScaleCapabilities (can_lcd, can_power_off, …)
        // are derived from the corresponding `*_command` methods, so the
        // two surfaces can never drift. One scale per row pins the
        // expected matrix.
        let decent = Scale::from_label("Decent Scale").unwrap().capabilities();
        assert!(decent.can_lcd);
        assert!(decent.can_power_off);
        assert!(!decent.can_beep);
        assert!(!decent.can_set_unit_grams);
        assert!(!decent.can_toggle_unit);
        assert_eq!(decent.heartbeat_interval_ms, Some(2_000));

        let skale = Scale::from_label("Skale II").unwrap().capabilities();
        assert!(skale.can_lcd);
        assert!(!skale.can_power_off);
        assert!(skale.heartbeat_interval_ms.is_none());

        let eureka = Scale::from_label("Eureka Precisa").unwrap().capabilities();
        assert!(!eureka.can_lcd);
        assert!(eureka.can_power_off);
        assert!(eureka.can_beep);
        assert!(eureka.can_set_unit_grams);

        let hiroia = Scale::from_label("Hiroia Jimmy").unwrap().capabilities();
        assert!(!hiroia.can_set_unit_grams);
        assert!(hiroia.can_toggle_unit);

        let difluid = Scale::from_label("Difluid Microbalance")
            .unwrap()
            .capabilities();
        assert!(difluid.can_set_unit_grams);
        assert!(!difluid.can_toggle_unit);

        let felicita = Scale::from_label("Felicita Arc").unwrap().capabilities();
        // A truly weight-only scale: every per-command flag is false.
        assert!(!felicita.can_lcd);
        assert!(!felicita.can_power_off);
        assert!(!felicita.can_beep);
        assert!(!felicita.can_set_unit_grams);
        assert!(!felicita.can_toggle_unit);
        assert!(felicita.heartbeat_interval_ms.is_none());
    }

    #[test]
    fn timemore_dot_wires_the_dot_protocol_end_to_end() {
        let mut dot = Scale::from_label("Timemore Dot").unwrap();
        // Name-only identification via the scan prefix (FFF0 is shared, so
        // the name carries the whole load, like Eureka / Solo).
        assert_eq!(
            Scale::identify("TIMEMORE-A1B2", &[]).unwrap().label(),
            "Timemore Dot"
        );
        // Capability surface: tare + timer commands, write-without-response,
        // and a battery read every 30 s.
        assert_eq!(dot.tare(), Some(timemore::TARE.to_vec()));
        assert_eq!(
            dot.timer(TimerCommand::Start),
            Some(timemore::TIMER_START.to_vec())
        );
        assert!(dot.uuids().command_write_no_response);
        assert_eq!(dot.capabilities().heartbeat_interval_ms, Some(30_000));
        assert_eq!(
            dot.heartbeat_command().unwrap(),
            [&timemore::READ_BATTERY[..]]
        );
        // Decenza's order: grams, standard mode, battery.
        assert_eq!(
            dot.connect_writes(),
            [
                &timemore::SET_UNIT_GRAMS[..],
                &timemore::SET_MODE_STANDARD[..],
                &timemore::READ_BATTERY[..],
            ]
        );
        assert!(!dot.capabilities().can_lcd);
        // The battery comes in its own frame and rides the next weight.
        let battery = [0xA5, 0x5A, 0x02, 0x05, 0x00, 0x02, 3, 64, 0, 0];
        assert_eq!(dot.parse_reading(&battery), None);
        let packet = [0xA5, 0x5A, 0x01, 0x01, 0x00, 0x04, 0, 0, 0x00, 0xB4, 0, 0];
        let reading = dot.parse_reading(&packet).unwrap();
        assert_eq!(reading.weight_g, 18.0);
        assert_eq!(reading.battery_percent, Some(64));
        // In ounces it is asked for grams until it confirms.
        assert_eq!(dot.unit_recovery(&packet), None);
        let unit = |opcode: u8| [0xA5, 0x5A, opcode, 0x06, 0x00, 0x01, 1, 0, 0];
        assert_eq!(dot.parse_reading(&unit(1)), None);
        assert_eq!(
            dot.unit_recovery(&packet),
            Some(UnitRecovery::Continue {
                bytes: &timemore::SET_UNIT_GRAMS
            })
        );
        assert_eq!(dot.parse_reading(&packet), None);
        assert_eq!(dot.parse_reading(&unit(3)), None);
        assert_eq!(dot.unit_recovery(&packet), None);
        assert!(dot.parse_reading(&packet).is_some());
    }

    #[test]
    fn acaia_tares_but_has_no_timer() {
        let mut acaia = Scale::from_label("Acaia Pyxis").unwrap();
        assert!(acaia.tare().is_some());
        assert_eq!(acaia.timer(TimerCommand::Reset), None);
    }

    #[test]
    fn uuids_are_exposed_for_the_transport_layer() {
        let uuids = Scale::from_label("Bookoo").unwrap().uuids();
        assert_eq!(uuids.service, bookoo::SERVICE_UUID);
        assert_eq!(uuids.command_write, bookoo::COMMAND_UUID);
    }

    #[test]
    fn sensor_lag_matches_the_per_scale_table() {
        assert_eq!(
            Scale::from_label("Hiroia Jimmy").unwrap().sensor_lag(),
            Duration::from_millis(250)
        );
        assert_eq!(
            Scale::from_label("Bookoo").unwrap().sensor_lag(),
            Duration::from_millis(500)
        );
        assert_eq!(
            Scale::from_label("Acaia Pyxis").unwrap().sensor_lag(),
            Duration::from_millis(690)
        );
        assert_eq!(
            Scale::from_label("Skale II").unwrap().sensor_lag(),
            Duration::from_millis(380)
        );
        // F-13: de1app `device_scale.tcl:221` lists the Dot at 0.50 s.
        assert_eq!(
            Scale::from_label("Timemore Dot").unwrap().sensor_lag(),
            Duration::from_millis(500)
        );
    }

    /// 01 P2-4: the Skale's exponent frame yields `inf` / `1e20`; the
    /// plausibility gate drops both, and every other scale's decode goes
    /// through the same gate.
    #[test]
    fn implausible_weights_are_dropped_for_every_scale() {
        let mut skale = Scale::from_label("Skale II").unwrap();
        assert_eq!(skale.parse_reading(&[0x00, 0x01, 0x00, 0x00, 0x7F]), None);
        assert_eq!(skale.parse_reading(&[0x00, 0x01, 0x00, 0x00, 0x14]), None);
        assert_eq!(skale.parse_weight(&[0x00, 0x01, 0x00, 0x00, 0x14]), None);
        // 10 kg is the edge: 1 x 10^4 g passes, 1 x 10^5 g does not.
        assert_eq!(
            skale.parse_weight(&[0x00, 0x01, 0x00, 0x00, 0x04]),
            Some(10_000.0)
        );
        assert_eq!(skale.parse_weight(&[0x00, 0x01, 0x00, 0x00, 0x05]), None);
        assert!(!is_plausible_weight(f32::NAN));
        assert!(!is_plausible_weight(-10_000.1));
        assert!(is_plausible_weight(-10_000.0));
    }
}

/// On-scale button decode (`scale-buttons.md`, #672).
#[cfg(test)]
mod button_tests {
    use super::*;

    fn press(button: u8, long: bool) -> Option<ButtonPress> {
        Some(ButtonPress { button, long })
    }

    /// A Decent frame `03 AA <button> <press> …` with its XOR in the last
    /// byte, in the 7- or 10-byte shape.
    fn decent_frame(len: usize, button: u8, press_code: u8) -> Vec<u8> {
        let mut frame = vec![0u8; len];
        frame[0] = 0x03;
        frame[1] = 0xAA;
        frame[2] = button;
        frame[3] = press_code;
        frame[len - 1] = frame[..len - 1].iter().fold(0, |a, b| a ^ b);
        frame
    }

    fn decent() -> Scale {
        Scale::from_label("Decent Scale").unwrap()
    }

    #[test]
    fn skale_button_decodes_circle_and_square() {
        // de1app `bluetooth.tcl:3226-3241` / decaid #715: byte 0, 1 = circle,
        // 2 = square; the Skale has no long press.
        let mut skale = Scale::from_label("Skale II").unwrap();
        assert_eq!(skale.parse_button(&[0x01]), press(1, false));
        assert_eq!(skale.parse_button(&[0x02, 0x00]), press(2, false));
        assert_eq!(skale.parse_button(&[]), None);
        assert_eq!(
            skale.capabilities().buttons,
            Some(ButtonLayout {
                kind: ButtonKind::CircleSquare,
                long_press: false,
            })
        );
    }

    #[test]
    fn decent_aa_frame_decodes_button_and_press() {
        for len in [7, 10] {
            let mut scale = decent();
            assert_eq!(scale.capabilities().buttons, None, "len {len}");
            assert_eq!(
                scale.parse_button(&decent_frame(len, 1, 1)),
                press(1, false)
            );
            assert_eq!(
                scale.parse_button(&decent_frame(len, 2, 1)),
                press(2, false)
            );
            assert_eq!(scale.parse_button(&decent_frame(len, 1, 2)), press(1, true));
            assert_eq!(scale.parse_button(&decent_frame(len, 2, 2)), press(2, true));
            // A seen 0xAA frame lights the buttons up; long press stays off.
            assert_eq!(
                scale.capabilities().buttons,
                Some(ButtonLayout {
                    kind: ButtonKind::OSquare,
                    long_press: false,
                }),
                "len {len}"
            );
        }
    }

    #[test]
    fn decent_aa_bad_xor_dropped() {
        for len in [7, 10] {
            let mut scale = decent();
            let mut bad = decent_frame(len, 1, 1);
            bad[len - 1] ^= 0xFF;
            assert_eq!(scale.parse_button(&bad), None, "len {len}");
            // A dropped frame doesn't prove the buttons.
            assert_eq!(scale.capabilities().buttons, None, "len {len}");
        }
    }

    #[test]
    fn decent_v1_0_skips_the_seven_byte_xor_only() {
        // The weight check's rule: v1.0/v1.1 firmware doesn't compute the
        // 7-byte XOR, so it isn't checked; the v1.2 frame's always is.
        let mut scale = decent();
        scale.absorb_unmatched_frame(&[0x03, 0x0A, 0x01, 0x01, 0x50, 0xFE, 0x00]);
        let mut seven = decent_frame(7, 2, 1);
        seven[6] ^= 0xFF;
        assert_eq!(scale.parse_button(&seven), press(2, false));
        let mut ten = decent_frame(10, 2, 1);
        ten[9] ^= 0xFF;
        assert_eq!(scale.parse_button(&ten), None);
    }

    #[test]
    fn unknown_button_ignored() {
        let mut skale = Scale::from_label("Skale II").unwrap();
        assert_eq!(skale.parse_button(&[0x03]), None);
        assert_eq!(skale.parse_button(&[0x00]), None);
        let mut scale = decent();
        for button in [0, 3, 0xFF] {
            assert_eq!(scale.parse_button(&decent_frame(7, button, 1)), None);
            assert_eq!(scale.parse_button(&decent_frame(10, button, 1)), None);
        }
        // Scales without buttons decode nothing.
        let mut bookoo = Scale::from_label("Bookoo").unwrap();
        assert_eq!(bookoo.parse_button(&[0x01]), None);
        assert_eq!(bookoo.capabilities().buttons, None);
    }

    #[test]
    fn unknown_press_code_is_short() {
        let mut scale = decent();
        for code in [0, 3, 0x7F, 0xFF] {
            assert_eq!(
                scale.parse_button(&decent_frame(7, 1, code)),
                press(1, false),
                "code {code}"
            );
        }
    }

    #[test]
    fn aa_frame_never_parsed_as_weight() {
        for len in [7, 10] {
            // Bytes 2-3 would read as a 25.7 g weight.
            let frame = decent_frame(len, 1, 1);
            let mut scale = decent();
            assert!(scale.is_button_frame(&frame));
            assert_eq!(scale.parse_reading(&frame), None, "len {len}");
            assert_eq!(decent_scale::parse_weight(&frame), None, "len {len}");
        }
        // A weight frame isn't a button frame, and other scales have none.
        let weight = [0x03, 0xCE, 0x00, 0xC8, 0, 0, 0x05];
        assert!(!decent().is_button_frame(&weight));
        assert!(
            !Scale::from_label("Skale II")
                .unwrap()
                .is_button_frame(&[0x03, 0xAA, 1, 1, 0, 0, 0])
        );
    }

    #[test]
    fn only_the_skale_and_the_eureka_precisa_get_a_battery_read() {
        for entry in SCALE_SCAN {
            let read = Scale::from_label(entry.label).unwrap().uuids().battery_read;
            let refresh = match entry.label {
                "Skale II" => Some(1_800_000),
                "Eureka Precisa" => None,
                other => {
                    assert_eq!(read, None, "{other}");
                    continue;
                }
            };
            let read = read.expect("a battery read");
            assert!(read.service.starts_with("0000180f-"));
            assert!(read.characteristic.starts_with("00002a19-"));
            assert_eq!(read.refresh_ms, refresh, "{}", entry.label);
            // Web Bluetooth only reaches services asked for up front.
            assert!(Scale::scan_uuids().service_uuids.contains(&read.service));
        }
    }
}
