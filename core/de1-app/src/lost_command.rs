//! What the person is told of a command they asked for that was lost with its
//! device's connection, or that the device didn't confirm. A command belongs
//! to the link it was asked for on and ends with it, so nothing sends it
//! again. The shells know how each write went; the words are here.

use de1_protocol::MachineState;

/// How the writes of one command went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LostWrites {
    /// Written.
    pub sent: u32,
    /// Never handed to the radio.
    pub unsent: u32,
    /// Handed to it, with no answer: they may have arrived.
    pub unsure: u32,
    /// One of them failed with its link.
    pub link_lost: bool,
}

/// The one message for the command `what` ("the tare") to `device` ("scale"),
/// or `None` if all its writes went out. A lost `stop` points to the machine.
#[must_use]
pub fn lost_command_text(
    device: &str,
    what: &str,
    writes: LostWrites,
    stop: bool,
) -> Option<String> {
    let text = match writes {
        LostWrites {
            unsent: 0,
            unsure: 0,
            ..
        } => return None,
        LostWrites {
            sent: 0, unsure: 0, ..
        } => format!("The {device} lost its connection, so {what} wasn’t sent."),
        LostWrites {
            link_lost: true, ..
        } => {
            let mut rest = what.chars();
            let first: String = rest
                .next()
                .into_iter()
                .flat_map(char::to_uppercase)
                .collect();
            format!(
                "The {device} lost its connection. {first}{} may not have arrived.",
                rest.as_str()
            )
        }
        _ => format!("The {device} didn’t confirm {what}. It may not have arrived."),
    };
    Some(if stop {
        format!("{text} If it is still running, stop it on the machine.")
    } else {
        text
    })
}

/// What a lost machine-state request is called in that message, by its state
/// byte. `asked`: the person asked for it just now. One the core sends on its
/// own time (after a flush or a profile upload, or for a scale's button) is
/// told of only if it starts something. `None`: not told of. A stop goes its
/// own way (`Command::Stop`).
#[must_use]
pub fn lost_request_name(state: u8, asked: bool) -> Option<&'static str> {
    match MachineState::try_from(state).ok()? {
        MachineState::Espresso => Some("the shot"),
        MachineState::Steam => Some("Steam"),
        MachineState::HotWater => Some("Hot water"),
        MachineState::HotWaterRinse => Some("the flush"),
        MachineState::Descale if asked => Some("the descale"),
        MachineState::Clean if asked => Some("the cleaning"),
        MachineState::SkipToNext if asked => Some("the skip"),
        MachineState::SteamRinse if asked => Some("the steam rinse"),
        MachineState::AirPurge if asked => Some("the purge"),
        MachineState::Sleep if asked => Some("Sleep"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(sent: u32, unsent: u32, unsure: u32, link_lost: bool) -> Option<String> {
        let writes = LostWrites {
            sent,
            unsent,
            unsure,
            link_lost,
        };
        lost_command_text("scale", "the tare", writes, false)
    }

    #[test]
    fn a_command_is_told_of_by_what_surely_went_out() {
        assert_eq!(text(3, 0, 0, false), None);
        assert_eq!(text(0, 0, 0, true), None, "held back on purpose");
        assert_eq!(
            text(0, 3, 0, true).as_deref(),
            Some("The scale lost its connection, so the tare wasn’t sent.")
        );
        let maybe = Some("The scale lost its connection. The tare may not have arrived.");
        assert_eq!(text(1, 2, 0, true).as_deref(), maybe);
        assert_eq!(text(0, 2, 1, true).as_deref(), maybe);
        assert_eq!(
            text(0, 0, 1, false).as_deref(),
            Some("The scale didn’t confirm the tare. It may not have arrived.")
        );
    }

    #[test]
    fn a_lost_stop_points_to_the_machine() {
        let writes = LostWrites {
            unsent: 1,
            link_lost: true,
            ..LostWrites::default()
        };
        assert_eq!(
            lost_command_text("DE1", "Stop", writes, true).as_deref(),
            Some(
                "The DE1 lost its connection, so Stop wasn’t sent. If it is still running, stop it on the machine."
            )
        );
    }

    #[test]
    fn a_request_is_named_if_asked_for_or_a_start() {
        let named = |asked| {
            (0..=u8::MAX)
                .filter(|s| lost_request_name(*s, asked).is_some())
                .collect::<Vec<_>>()
        };
        assert_eq!(named(false), [4, 5, 6, 15]);
        assert_eq!(named(true), [0, 4, 5, 6, 10, 14, 15, 16, 18, 20]);
    }
}
