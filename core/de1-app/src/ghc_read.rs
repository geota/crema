//! The `GhcInfo` read the start policy waits for, retried until it lands
//! (#653).
//!
//! The shells read `GhcInfo` once, with the rest of the machine's identity
//! ([`connect_identity_registers`](crate::connect_identity_registers)). Until
//! the reply lands the start policy is `Unknown`, which fails closed, so one
//! dropped reply would leave a machine without a GHC unable to start from the
//! app until a reconnect. Decenza retries this read for the same reason
//! (#1810, `issueMMRReadWithRetry`).
//!
//! So the core asks again itself: [`GHC_READ_FIRST_RETRY`] after the first
//! state report of a link, while the word is still unread, then with the gap
//! doubling up to [`GHC_READ_MAX_GAP`], until it lands or the link drops. The
//! request is the same one-word `ReadFromMMR` write the shells' own read
//! sends ([`read_mmr`](CremaCore::read_mmr)), so its reply lands the usual way.
//! Never during a firmware flash (the read waits for the next try) and never
//! on a read-only mirror.

use std::time::Duration;

use de1_protocol::MmrRegister;

use crate::{CoreOutput, CremaCore};

/// How long after a link's first state report the core asks for `GhcInfo`
/// itself when the shells' read hasn't landed.
pub const GHC_READ_FIRST_RETRY: Duration = Duration::from_secs(3);

/// The longest gap between the core's `GhcInfo` reads.
pub const GHC_READ_MAX_GAP: Duration = Duration::from_secs(30);

/// When the next read goes out, and the gap after it.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct GhcRead {
    next_at: Option<Duration>,
    gap: Duration,
}

impl CremaCore {
    /// The link's first state report: start waiting for the word, if unread.
    pub(crate) fn arm_ghc_read(&mut self) {
        if self.read_only || self.ghc_info_read() {
            return;
        }
        self.ghc_read = GhcRead {
            next_at: Some(self.clock + GHC_READ_FIRST_RETRY),
            gap: GHC_READ_FIRST_RETRY,
        };
    }

    /// The word landed, or the link is gone: no more reads.
    pub(crate) fn settle_ghc_read(&mut self) {
        self.ghc_read = GhcRead::default();
    }

    /// The next read, for the wake hint.
    pub(crate) fn ghc_read_deadline(&self) -> Option<Duration> {
        self.ghc_read.next_at
    }

    /// Per tick: a due read goes out while the word is unread.
    pub(crate) fn drive_ghc_read(&mut self, now: Duration, out: &mut CoreOutput) {
        let Some(at) = self.ghc_read.next_at else {
            return;
        };
        if now < at {
            return;
        }
        if self.read_only || self.ghc_info_read() {
            self.settle_ghc_read();
            return;
        }
        let gap = (self.ghc_read.gap * 2).min(GHC_READ_MAX_GAP);
        self.ghc_read = GhcRead {
            next_at: Some(now + gap),
            gap,
        };
        // A flash holds the link: this try waits for the next.
        if !self.firmware_locks_writes() {
            let read = self.read_mmr(MmrRegister::GhcInfo);
            out.commands.extend(read.commands);
        }
    }
}
