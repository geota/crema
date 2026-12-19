//! The sans-IO grinder driver contract: what the core calls, what it gets back.

use de1_device::{DeviceKind, RegistryRow};
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::bookoo_motto80::{self, Motto80};
use crate::capabilities::{GrinderCapabilities, RpmObservation, SettingKind, SettingObservation};
use crate::reading::{GrinderInfo, GrinderPreset, GrinderReading, GrinderWriteError, PresetSlot};

/// Every grinder Crema can identify, in match order.
pub const GRINDERS: &[RegistryRow] = &[RegistryRow {
    kind: DeviceKind::Grinder,
    model: bookoo_motto80::MODEL,
    name_prefixes: &[bookoo_motto80::NAME_PREFIX],
    services: &[bookoo_motto80::SERVICE],
}];

/// The GATT UUIDs a shell needs for a connected grinder.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GrinderUuids {
    /// The grinder's service.
    pub service: &'static str,
    /// Subscribe to this one; its notifications go to the core as
    /// `Source::GrinderNotify`.
    pub notify: &'static str,
    /// `Command::WriteGrinder` bytes go here.
    pub write: &'static str,
    /// Write with response (true) or without.
    pub write_with_response: bool,
}

/// Why a grinder link counts as dead. The shell drops the link and
/// reconnects.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum GrinderLinkDeadReason {
    /// Nothing valid arrived within 5 s of the handshake.
    NoFirstReading,
    /// No valid reading for 5 s.
    Silent,
    /// Too many malformed frames in a row.
    Malformed,
    /// A setting write got no reply within 6.5 s. A late reply couldn't be
    /// told from the answer to a new write, so the session ends.
    WriteUnanswered,
}

/// One setting write a grinder accepts, with its value.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content")]
pub enum GrinderWrite {
    /// The grinding speed.
    GrindRpm {
        /// rpm.
        rpm: u32,
    },
    /// The bean-feeder speed.
    FeedRpm {
        /// rpm.
        rpm: u32,
    },
    /// The selected preset, or manual mode.
    Preset {
        /// Which.
        slot: PresetSlot,
    },
}

impl std::fmt::Display for GrinderWrite {
    /// What was written, as a person reads it.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GrinderWrite::GrindRpm { rpm } => write!(f, "the grinding speed ({rpm} rpm)"),
            GrinderWrite::FeedRpm { rpm } => write!(f, "the feeder speed ({rpm} rpm)"),
            GrinderWrite::Preset {
                slot: crate::PresetSlot::Manual,
            } => f.write_str("manual mode"),
            GrinderWrite::Preset {
                slot: crate::PresetSlot::Slot { index },
            } => write!(f, "preset slot {index}"),
        }
    }
}

/// Why a driver sent nothing for a write. Nothing is queued: the caller asks
/// again when the reason is gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum GrinderWriteRefused {
    /// The value is outside the range the grinder accepts.
    OutOfRange,
    /// The grinder hasn't reported a firmware that takes writes.
    FirmwareUnconfirmed,
    /// The grinder isn't idle (or hasn't reported its state yet).
    NotIdle,
    /// Another request is waiting for its reply.
    Busy,
    /// The session has ended, or hasn't started.
    SessionEnded,
    /// This core is a read-only mirror: another device drives the grinder.
    ReadOnly,
    /// A DE1 firmware update owns the radio until it is done.
    FirmwareUpdating,
}

impl std::fmt::Display for GrinderWriteRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            GrinderWriteRefused::OutOfRange => "the value is out of range",
            GrinderWriteRefused::FirmwareUnconfirmed => "the grinder's firmware is not confirmed",
            GrinderWriteRefused::NotIdle => "the grinder is not idle",
            GrinderWriteRefused::Busy => "another grinder request is in flight",
            GrinderWriteRefused::SessionEnded => "the grinder session has ended",
            GrinderWriteRefused::ReadOnly => "another device drives the grinder",
            GrinderWriteRefused::FirmwareUpdating => "a machine firmware update is running",
        })
    }
}

impl std::error::Error for GrinderWriteRefused {}

/// Why Crema won't use a grinder. The shell disconnects and does not retry.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum UnsupportedReason {
    /// Its firmware is older than the protocol needs.
    FirmwareTooOld {
        /// The firmware it reported, for display.
        found: String,
        /// The oldest firmware that works, for display.
        min: String,
    },
}

/// What a driver reports.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum GrinderEvent {
    /// The first valid reading after connect arrived (it follows as a
    /// [`Reading`](Self::Reading)).
    Ready {
        /// What the grinder has said about itself so far.
        info: GrinderInfo,
    },
    /// A decoded reading.
    Reading(GrinderReading),
    /// The grinder's info changed after [`Ready`](Self::Ready).
    Info(GrinderInfo),
    /// The grinder can't be used. The driver says nothing more.
    Unsupported {
        /// Why.
        reason: UnsupportedReason,
    },
    /// The link looks dead. The driver says nothing more.
    LinkDead {
        /// Why.
        reason: GrinderLinkDeadReason,
    },
    /// The grinder accepted a write: its reply echoed the value. The next
    /// readings show it; this changes no reading.
    WriteDone {
        /// What was written.
        write: GrinderWrite,
    },
    /// The grinder rejected a write. The session goes on.
    WriteFailed {
        /// What was sent.
        write: GrinderWrite,
        /// Why the grinder said no.
        error: GrinderWriteError,
    },
    /// The grinder's stored presets (the once-per-session export).
    Presets(Vec<GrinderPreset>),
}

/// Counters for the Devices page and bug reports.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GrinderDiagnostics {
    /// Frames the reassembler rejected.
    pub malformed_frames: u32,
    /// Fields present but mistyped or out of range (each left out).
    pub out_of_range_fields: u32,
    /// Complete messages that weren't readable JSON, or a reading without a
    /// state.
    pub unreadable_messages: u32,
}

#[derive(Debug, Clone)]
enum Model {
    Motto80(Box<Motto80>),
}

/// One connection to one grinder. The core builds one per connect and drops
/// it on disconnect; nothing carries over.
#[derive(Debug, Clone)]
pub struct GrinderDriver {
    model: Model,
}

impl GrinderDriver {
    /// A driver for a model id from [`GRINDERS`].
    #[must_use]
    pub fn from_model(model: &str) -> Option<Self> {
        let model = match model {
            bookoo_motto80::MODEL => Model::Motto80(Box::new(Motto80::new())),
            _ => return None,
        };
        Some(GrinderDriver { model })
    }

    /// The grinder a connected device is: a discovered service that belongs
    /// to one model, else the advertised name (case-insensitive prefix).
    #[must_use]
    pub fn identify(advertised_name: &str, discovered_services: &[String]) -> Option<Self> {
        let by_service = GRINDERS.iter().find(|row| {
            row.services.iter().any(|s| {
                discovered_services
                    .iter()
                    .any(|d| d.eq_ignore_ascii_case(s))
            })
        });
        by_service
            .or_else(|| RegistryRow::find(GRINDERS, advertised_name))
            .and_then(|row| Self::from_model(row.model))
    }

    /// The model id.
    #[must_use]
    pub fn model(&self) -> &'static str {
        match self.model {
            Model::Motto80(_) => bookoo_motto80::MODEL,
        }
    }

    /// The GATT UUIDs.
    #[must_use]
    pub fn uuids(&self) -> GrinderUuids {
        match self.model {
            Model::Motto80(_) => GrinderUuids {
                service: bookoo_motto80::SERVICE,
                notify: bookoo_motto80::TX,
                write: bookoo_motto80::RX,
                write_with_response: true,
            },
        }
    }

    /// What it reports and accepts. `commands` stays empty until the grinder
    /// has reported a firmware that takes writes.
    #[must_use]
    pub fn capabilities(&self) -> GrinderCapabilities {
        match &self.model {
            Model::Motto80(m) => GrinderCapabilities {
                setting: Some(SettingObservation {
                    kind: SettingKind::Numeric {
                        min: 0.0,
                        max: 999.0,
                        step: 1.0,
                    },
                    unit: "μm".to_owned(),
                    calibrated: true,
                    // Owner decision 2 (2026-11-22): both decaid Motto drivers
                    // and Sipquel record `bladeGap` as the grind, so Crema does.
                    physical: true,
                }),
                grind_rpm: Some(RpmObservation {
                    min: 500,
                    max: 1_500,
                    measured: false,
                }),
                feed_rpm: Some(RpmObservation {
                    min: 10,
                    max: 65,
                    measured: false,
                }),
                reports_state: true,
                reports_grind_count: true,
                reports_humidity: true,
                reports_weight: false,
                commands: m.commands(),
            },
        }
    }

    /// What it has said about itself.
    #[must_use]
    pub fn info(&self) -> GrinderInfo {
        match &self.model {
            Model::Motto80(m) => m.info(),
        }
    }

    /// Counters for diagnostics.
    #[must_use]
    pub fn diagnostics(&self) -> GrinderDiagnostics {
        match &self.model {
            Model::Motto80(m) => m.diagnostics(),
        }
    }

    /// The bytes to write, in order, right after subscribing (the Motto's
    /// handshake). `max_packet` is `min(MTU - 3, 512)`, or 20 when the MTU is
    /// unknown. Starts the first-reading deadline.
    pub fn connect_writes(&mut self, max_packet: usize, now_ms: u64) -> Vec<Vec<u8>> {
        match &mut self.model {
            Model::Motto80(m) => m.connect_writes(max_packet, now_ms),
        }
    }

    /// Feed one notification. Never panics.
    pub fn on_notification(&mut self, bytes: &[u8], now_ms: u64) -> Vec<GrinderEvent> {
        match &mut self.model {
            Model::Motto80(m) => m.on_notification(bytes, now_ms),
        }
    }

    /// Set the grinding speed: the frames to write, in order, or why nothing
    /// was sent. Only while the grinder is idle, on confirmed firmware, with
    /// no other request in flight; the reply is a
    /// [`WriteDone`](GrinderEvent::WriteDone) or
    /// [`WriteFailed`](GrinderEvent::WriteFailed), and none within 6.5 s
    /// ends the session.
    ///
    /// # Errors
    ///
    /// [`GrinderWriteRefused`] when nothing was sent.
    pub fn set_grind_rpm(
        &mut self,
        rpm: u32,
        now_ms: u64,
    ) -> Result<Vec<Vec<u8>>, GrinderWriteRefused> {
        self.write(GrinderWrite::GrindRpm { rpm }, now_ms)
    }

    /// Set the bean-feeder speed, as [`set_grind_rpm`](Self::set_grind_rpm).
    ///
    /// # Errors
    ///
    /// [`GrinderWriteRefused`] when nothing was sent.
    pub fn set_feed_rpm(
        &mut self,
        rpm: u32,
        now_ms: u64,
    ) -> Result<Vec<Vec<u8>>, GrinderWriteRefused> {
        self.write(GrinderWrite::FeedRpm { rpm }, now_ms)
    }

    /// Select a preset or manual mode, as [`set_grind_rpm`](Self::set_grind_rpm).
    ///
    /// # Errors
    ///
    /// [`GrinderWriteRefused`] when nothing was sent.
    pub fn select_preset(
        &mut self,
        slot: PresetSlot,
        now_ms: u64,
    ) -> Result<Vec<Vec<u8>>, GrinderWriteRefused> {
        self.write(GrinderWrite::Preset { slot }, now_ms)
    }

    fn write(
        &mut self,
        write: GrinderWrite,
        now_ms: u64,
    ) -> Result<Vec<Vec<u8>>, GrinderWriteRefused> {
        match &mut self.model {
            Model::Motto80(m) => m.write(write, now_ms),
        }
    }

    /// Whether a request may go out now: confirmed firmware, a live session,
    /// no request in flight, the grinder idle. What every setter and the
    /// preset export check first; the core adds its own holds on top.
    ///
    /// # Errors
    ///
    /// [`GrinderWriteRefused`] naming the first check that fails.
    pub fn may_write(&self) -> Result<(), GrinderWriteRefused> {
        match &self.model {
            Model::Motto80(m) => m.may_send(),
        }
    }

    /// The shell wrote one of a request's frames at `now_ms`: the reply
    /// deadline runs from the last frame written, not from when the frames
    /// were built, so a write held behind the machine's urgent ones still
    /// gets its full wait. A no-op with nothing in flight (the handshake).
    pub fn frame_written(&mut self, now_ms: u64) {
        match &mut self.model {
            Model::Motto80(m) => m.frame_written(now_ms),
        }
    }

    /// The shell sent none of the in-flight setting write's frames: free
    /// the request slot, as if it had never been built. A no-op for any
    /// other request (the preset export) or with nothing in flight.
    pub fn withdraw_write(&mut self) {
        match &mut self.model {
            Model::Motto80(m) => m.withdraw_write(),
        }
    }

    /// The preset export's frames, once per session: `Some` the first time
    /// the grinder is idle on confirmed firmware with nothing in flight, then
    /// `None` for good. It takes the single request slot like a write; its
    /// reply is a [`Presets`](GrinderEvent::Presets). A failed, unreadable or
    /// unanswered export (6.5 s) frees the slot, keeps the session and is not
    /// retried.
    pub fn preset_export_writes(&mut self, now_ms: u64) -> Option<Vec<Vec<u8>>> {
        match &mut self.model {
            Model::Motto80(m) => m.preset_export_writes(now_ms),
        }
    }

    /// Advance the timers (first reading, silence, the reply deadline).
    pub fn tick(&mut self, now_ms: u64) -> Vec<GrinderEvent> {
        match &mut self.model {
            Model::Motto80(m) => m.tick(now_ms),
        }
    }

    /// What to record in the capture file for one notification: zero or more
    /// frames with every private field redacted. Kept apart from decoding.
    pub fn redact_for_capture(&mut self, bytes: &[u8], now_ms: u64) -> Vec<Vec<u8>> {
        match &mut self.model {
            Model::Motto80(m) => m.redact_for_capture(bytes, now_ms),
        }
    }
}
