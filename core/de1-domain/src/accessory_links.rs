//! The Bluetooth links that wait while a shot runs (#884): the dose scale, the
//! grinder and the milk thermometer. The DE1 and the cup scale never wait. The
//! shells own the radio and apply the wait; its cap is here for both.

/// The longest a shot keeps those links from connecting, ms: a shot whose end
/// never arrives can't keep them away for good.
pub const SHOT_HOLD_MAX_MS: u32 = 3 * 60 * 1000;
