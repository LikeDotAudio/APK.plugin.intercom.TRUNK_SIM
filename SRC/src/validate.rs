// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Double validation: a line is applied only once the same text has arrived
//! over BOTH transports — the caster's Ward-Beck TCP port and its MQTT twin on
//! `trunk_sim/{protocol}/Frame/{frame}/line`.
//!
//! Ported from the Trunk-Caster SDK's `mqtt::Validator` (INTERCOM.Caster
//! `SRC/TRUNK-CASTER-SDK/src/mqtt.rs`), unchanged in behaviour: copies are
//! paired first-in first-out per text, a copy whose twin does not come within
//! the window is dropped and reported, and two copies on the SAME transport
//! never pair with each other.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

/// Which transport a copy came over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Path {
    Tcp,
    Mqtt,
}

impl Path {
    /// The reason a lone copy is rejected with — frame-sim's words, so a
    /// reader of `…/reject` sees what it saw before the rewrite.
    pub fn lone_reason(self) -> &'static str {
        match self {
            Path::Tcp => "only via ward-beck",
            Path::Mqtt => "only via mqtt",
        }
    }
}

#[derive(Debug)]
pub struct Validator {
    window: Duration,
    pending: HashMap<String, (VecDeque<Instant>, VecDeque<Instant>)>,
    pub validated: u64,
    pub rejected: u64,
}

impl Validator {
    pub fn new(window: Duration) -> Self {
        Validator { window, pending: HashMap::new(), validated: 0, rejected: 0 }
    }

    /// Offer one copy, arrived `now`. True when it completes a pair: the line
    /// is double validated and may be applied.
    pub fn offer_at(&mut self, text: &str, path: Path, now: Instant) -> bool {
        let e = self.pending.entry(text.to_string()).or_default();
        let (mine, twin) = match path {
            Path::Tcp => (&mut e.0, &mut e.1),
            Path::Mqtt => (&mut e.1, &mut e.0),
        };
        if twin.pop_front().is_some() {
            if e.0.is_empty() && e.1.is_empty() {
                self.pending.remove(text);
            }
            self.validated += 1;
            return true;
        }
        mine.push_back(now);
        false
    }

    pub fn offer(&mut self, text: &str, path: Path) -> bool {
        self.offer_at(text, path, Instant::now())
    }

    /// Copies that waited past the window without a twin, as (text, the path
    /// they came over). They are dropped and counted as rejected.
    pub fn expire_at(&mut self, now: Instant) -> Vec<(String, Path)> {
        let w = self.window;
        let mut out = Vec::new();
        self.pending.retain(|text, (tcp, mqtt)| {
            for (q, p) in [(&mut *tcp, Path::Tcp), (&mut *mqtt, Path::Mqtt)] {
                while q.front().is_some_and(|t| now.duration_since(*t) > w) {
                    q.pop_front();
                    out.push((text.clone(), p));
                }
            }
            !(tcp.is_empty() && mqtt.is_empty())
        });
        self.rejected += out.len() as u64;
        out
    }

    pub fn expire(&mut self) -> Vec<(String, Path)> {
        self.expire_at(Instant::now())
    }

    /// Copies still waiting for their twin.
    pub fn waiting(&self) -> usize {
        self.pending.values().map(|(a, b)| a.len() + b.len()).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_pair_only_across_transports() {
        let mut v = Validator::new(Duration::from_secs(5));
        assert!(!v.offer("A", Path::Tcp));
        assert!(!v.offer("A", Path::Tcp));
        assert!(v.offer("A", Path::Mqtt));
        assert!(v.offer("A", Path::Mqtt));
        assert!(!v.offer("A", Path::Mqtt));
        assert_eq!(v.validated, 2);
        assert_eq!(v.waiting(), 1);
    }

    #[test]
    fn a_lone_copy_expires_with_the_transport_it_came_over() {
        let mut v = Validator::new(Duration::from_millis(100));
        let t0 = Instant::now();
        assert!(!v.offer_at("B", Path::Mqtt, t0));
        assert!(v.expire_at(t0 + Duration::from_millis(50)).is_empty());
        let gone = v.expire_at(t0 + Duration::from_millis(150));
        assert_eq!(gone, vec![("B".to_string(), Path::Mqtt)]);
        assert_eq!(v.rejected, 1);
        assert_eq!(v.waiting(), 0);
        assert_eq!(Path::Mqtt.lone_reason(), "only via mqtt");
    }

    #[test]
    fn different_texts_never_pair() {
        let mut v = Validator::new(Duration::from_secs(5));
        assert!(!v.offer("A", Path::Tcp));
        assert!(!v.offer("B", Path::Mqtt));
        assert_eq!(v.validated, 0);
        assert_eq!(v.waiting(), 2);
    }
}
