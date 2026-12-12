//! Connection health monitoring ([MS-RDPBCGR] 1.3.10): the host's Heartbeat PDU
//! (2.2.16.1), by which a client tells a host that has gone from one whose screen
//! is still.
//!
//! A client that claims it in its core data
//! ([`super::gcc::ConferenceCreateRequest::heartbeat`]) is sent one on the message
//! channel in every interval the host sends nothing else, so a connection that is
//! up is never quiet for longer than that. Each says how long the interval is and
//! how many of them missed should make the client warn its user, which is what
//! this client does with it ([`crate::engine::Silence`]). It answers none of them:
//! the PDU has no reply.

use std::time::Duration;

use super::share;
use super::wire::{Malformed, Reader};

/// `SEC_HEARTBEAT`, on every Heartbeat PDU.
const HEARTBEAT: u16 = 0x4000;

/// One Heartbeat PDU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Heartbeat {
    /// `period`: the seconds between heartbeats.
    pub period: u8,
    /// `count1`: how many missed should make the client warn.
    pub warn_after: u8,
    /// `count2`: how many more missed after that should make it reconnect, which
    /// this client leaves to the connection ending.
    pub reconnect_after: u8,
}

impl Heartbeat {
    /// How long the host may say nothing before the client warns: `warn_after`
    /// periods, each at least a second and at least one of them, so that a host
    /// that states a zero is not found silent between two heartbeats.
    pub fn silence(&self) -> Duration {
        Duration::from_secs(u64::from(self.period.max(1)) * u64::from(self.warn_after.max(1)))
    }
}

/// A message-channel PDU, from its security header on, as a Heartbeat PDU, or
/// `None` for one that is something else.
pub fn read(payload: &[u8]) -> Result<Option<Heartbeat>, Malformed> {
    let mut r = Reader::new("a Heartbeat PDU", payload);
    if share::read_security_header(&mut r)? & HEARTBEAT == 0 {
        return Ok(None);
    }
    r.skip(1)?; // reserved
    Ok(Some(Heartbeat {
        period: r.u8()?,
        warn_after: r.u8()?,
        reconnect_after: r.u8()?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_heartbeat_says_its_period_and_its_counts() {
        let said = read(&[0x00, 0x40, 0x00, 0x00, 0x00, 0x01, 0x05, 0x14])
            .unwrap()
            .expect("a heartbeat");
        assert_eq!(
            said,
            Heartbeat {
                period: 1,
                warn_after: 5,
                reconnect_after: 20
            }
        );
        assert_eq!(said.silence(), Duration::from_secs(5));
    }

    #[test]
    fn a_zero_period_or_count_still_allows_a_second() {
        let said = Heartbeat {
            period: 0,
            warn_after: 0,
            reconnect_after: 0,
        };
        assert_eq!(said.silence(), Duration::from_secs(1));
    }

    #[test]
    fn network_detection_is_not_a_heartbeat() {
        assert_eq!(
            read(&[0x00, 0x10, 0x00, 0x00, 0x06, 0x00, 0x01, 0x00, 0x01, 0x10]).unwrap(),
            None
        );
    }

    #[test]
    fn a_heartbeat_cut_short_is_refused() {
        assert!(read(&[0x00, 0x40, 0x00, 0x00, 0x00, 0x01]).is_err());
        assert!(read(&[0x00]).is_err());
    }
}
