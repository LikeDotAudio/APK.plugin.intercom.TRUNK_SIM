// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! One protocol's simulated frames: their matrices, and what a line does to them.
//!
//! Pure state, no socket: [`crate::worker`] owns the TCP port and the bus and
//! hands lines in here. Ported from frame-sim's `Sim` (INTERCOM.Caster
//! `SRC/TRUNK-SIMULATOR/frame-sim/src/main.rs`) with the Ward-Beck line taken
//! from the contract (`apkaudio_contracts::trunk::Line`).

use crate::roster::FrameInfo;
use crate::validate::{Path, Validator};
use apkaudio_contracts::trunk::{Line, WIRE_VERSION};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

/// A simulated frame: its closed crosspoints and the names on its ports.
#[derive(Debug, Clone, Default)]
pub struct Frame {
    pub site: String,
    pub user_ports: usize,
    pub casters: usize,
    pub closed: BTreeSet<(String, String)>,
    pub names: BTreeMap<String, String>,
    pub applied: u64,
    pub rejects: u64,
    pub checked_in_at: Option<String>,
}

/// What one line did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Not ours (another protocol's frame, or a check-in).
    Ignored,
    /// One copy of a pair; waiting for its twin.
    Waiting,
    /// Applied to a frame's matrix: echo it on TCP and ack it on `…/ack`.
    Applied { frame: String },
    /// An end-to-end line touching one of our frames: names learned, nothing switched.
    Noted,
    /// Ours, but not applicable (`reason`): reported on `…/reject`.
    Refused { frame: String, reason: String },
}

/// What a re-host did: frames dropped, and frames whose SimFrame is new or changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hosted {
    pub gone: Vec<String>,
    pub changed: Vec<String>,
}

#[derive(Debug)]
pub struct ProtocolSim {
    pub protocol: String,
    pub frames: BTreeMap<String, Frame>,
    validator: Validator,
    double_validate: bool,
}

impl ProtocolSim {
    pub fn new(protocol: &str, validate: Duration, double_validate: bool) -> Self {
        ProtocolSim { protocol: protocol.to_string(), frames: BTreeMap::new(), validator: Validator::new(validate), double_validate }
    }

    /// Host exactly these frames (the roster's latest word). Returns the ids
    /// that stopped being hosted, so their retained state can be erased, and
    /// the ids that are new or whose site changed — the only frames whose
    /// SimFrame document a re-host alters (ROAD-3457: a re-host used to
    /// restate every frame of the protocol).
    pub fn host(&mut self, wanted: &[FrameInfo]) -> Hosted {
        let keep: BTreeSet<&str> = wanted.iter().map(|f| f.id.as_str()).collect();
        let gone: Vec<String> = self.frames.keys().filter(|id| !keep.contains(id.as_str())).cloned().collect();
        for id in &gone {
            self.frames.remove(id);
        }
        let mut changed = Vec::new();
        for f in wanted {
            let fresh = !self.frames.contains_key(&f.id);
            let e = self.frames.entry(f.id.clone()).or_default();
            if fresh || e.site != f.site {
                changed.push(f.id.clone());
            }
            e.site = f.site.clone();
            e.user_ports = f.user_ports;
            e.casters = f.casters;
        }
        Hosted { gone, changed }
    }

    /// The caster's own check-in for a frame of ours (`SITE,FRAME,CHECKIN,…`):
    /// it may name the frame's site before the retained document arrives.
    pub fn adopt_checkin(&mut self, l: &Line) {
        if let Some(f) = self.frames.get_mut(&l.frame) {
            f.site = l.site.clone();
        }
    }

    /// One copy of a line arrived over `path`.
    pub fn receive(&mut self, l: &Line, path: Path) -> Outcome {
        if l.is_checkin() || !self.touches(l) {
            return Outcome::Ignored;
        }
        if self.double_validate && !self.validator.offer(&l.render(), path) {
            return Outcome::Waiting;
        }
        if path == Path::Mqtt && !self.double_validate {
            // Without double validation the TCP copy alone applies; an MQTT
            // copy would apply the same line twice.
            return Outcome::Ignored;
        }
        self.apply(l)
    }

    /// Copies whose twin never came: (frame, `reason|line`) for each of ours.
    pub fn expire(&mut self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for (text, path) in self.validator.expire() {
            let Ok(l) = Line::parse(&text) else { continue };
            if let Some(f) = self.frames.get_mut(&l.frame) {
                f.rejects += 1;
                out.push((l.frame.clone(), apkaudio_contracts::trunk::render_reject(path.lone_reason(), &text)));
            }
        }
        out
    }

    fn touches(&self, l: &Line) -> bool {
        self.frames.contains_key(&l.frame) || self.frames.contains_key(&l.out_frame)
    }

    /// Apply a validated line. frame-sim's rules: an end-to-end line only
    /// teaches names; a local line switches one crosspoint on a port that exists.
    pub fn apply(&mut self, l: &Line) -> Outcome {
        if !l.is_local() {
            let mut ours = false;
            for (frame, port, name) in [(&l.frame, &l.input, &l.input_name), (&l.out_frame, &l.output, &l.output_name)] {
                if let Some(f) = self.frames.get_mut(frame) {
                    f.names.insert(port.clone(), name.clone());
                    ours = true;
                }
            }
            return if ours { Outcome::Noted } else { Outcome::Ignored };
        }
        let Some(f) = self.frames.get_mut(&l.frame) else { return Outcome::Ignored };
        if !valid_port(&l.input, f.user_ports, f.casters) || !valid_port(&l.output, f.user_ports, f.casters) {
            f.rejects += 1;
            return Outcome::Refused { frame: l.frame.clone(), reason: "no such port".into() };
        }
        let key = (l.input.clone(), l.output.clone());
        if l.close {
            f.closed.insert(key);
            f.names.insert(l.input.clone(), l.input_name.clone());
            f.names.insert(l.output.clone(), l.output_name.clone());
        } else {
            f.closed.remove(&key);
        }
        f.applied += 1;
        Outcome::Applied { frame: l.frame.clone() }
    }

    /// The announce frame-sim sends on connect: "I host every frame of this
    /// protocol" — a CHECKIN for `<protocol>-*`.
    pub fn announce(&self, site: &str, when: &str) -> Line {
        Line::checkin(site, &format!("{}-*", self.protocol), when, 0)
    }

    /// One frame's full check-in: the CHECKIN header and a CLOSE line per closed crosspoint.
    pub fn checkin_lines(&mut self, frame: &str, when: &str) -> Vec<Line> {
        let Some(f) = self.frames.get_mut(frame) else { return Vec::new() };
        f.checked_in_at = Some(when.to_string());
        let mut out = vec![Line::checkin(&f.site, frame, when, f.closed.len())];
        let name = |p: &str| f.names.get(p).cloned().unwrap_or_else(|| p.to_string());
        for (i, o) in &f.closed {
            out.push(Line {
                site: f.site.clone(),
                frame: frame.to_string(),
                input: i.clone(),
                input_name: name(i),
                close: true,
                output_name: name(o),
                output: o.clone(),
                out_frame: frame.to_string(),
                out_site: f.site.clone(),
            });
        }
        out
    }

    /// The retained SimFrame document (contracts/TRUNK.md) for one frame.
    pub fn state_doc(&self, frame: &str) -> Option<Value> {
        let f = self.frames.get(frame)?;
        let closed: Vec<Value> = f.closed.iter().map(|(i, o)| json!({"input": i, "output": o})).collect();
        Some(json!({
            "wire_version": WIRE_VERSION,
            "protocol": self.protocol,
            "frame": frame,
            "site": f.site,
            "closed": closed,
            "checked_in_at": f.checked_in_at,
            "applied": f.applied,
            "rejects": f.rejects,
        }))
    }

    /// The protocol's device fields (`trunk_sim/Device/<protocol>/<field>`).
    pub fn device_fields(&self, link: &str, caster: &str) -> Vec<(&'static str, String)> {
        let closed: usize = self.frames.values().map(|f| f.closed.len()).sum();
        let applied: u64 = self.frames.values().map(|f| f.applied).sum();
        let rejects: u64 = self.frames.values().map(|f| f.rejects).sum();
        let last = self.frames.values().filter_map(|f| f.checked_in_at.clone()).max().unwrap_or_default();
        vec![
            ("name", format!("{} simulator", self.protocol)),
            ("model", "frame-sim".into()),
            ("protocol", self.protocol.clone()),
            ("status", link.into()),
            ("caster", caster.into()),
            ("frames", self.frames.len().to_string()),
            ("frame_ids", self.frames.keys().cloned().collect::<Vec<_>>().join(", ")),
            ("closed", closed.to_string()),
            ("applied", applied.to_string()),
            ("validated", self.validator.validated.to_string()),
            ("rejects", rejects.to_string()),
            ("waiting", self.validator.waiting().to_string()),
            ("checked_in_at", last),
            ("last_online", apkaudio_contracts::presence::ONLINE_NOW.into()),
        ]
    }
}

/// `U<nn>` below the user-port count, or `C<n>` below the caster count — the
/// contract's spelling (`parse_port`).
pub fn valid_port(p: &str, user_ports: usize, casters: usize) -> bool {
    match apkaudio_contracts::trunk::parse_port(p) {
        Some(("user", n)) => n < user_ports,
        Some(("caster", n)) => n < casters,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sim(double: bool) -> ProtocolSim {
        let mut s = ProtocolSim::new("dante", Duration::from_secs(3), double);
        s.host(&[FrameInfo { id: "dante-01".into(), protocol: "dante".into(), site: "HQ".into(), user_ports: 56, casters: 8 }]);
        s
    }

    #[test]
    fn a_line_is_applied_only_when_both_copies_arrived() {
        let mut s = sim(true);
        let l = Line::parse("HQ,dante-01,U00,Andrey,CLOSE,Sam,U05,dante-01,HQ").unwrap();
        assert_eq!(s.receive(&l, Path::Tcp), Outcome::Waiting);
        assert!(s.frames["dante-01"].closed.is_empty(), "one copy switches nothing");
        assert_eq!(s.receive(&l, Path::Mqtt), Outcome::Applied { frame: "dante-01".into() });
        assert!(s.frames["dante-01"].closed.contains(&("U00".into(), "U05".into())));
        let open = l.flipped();
        assert_eq!(s.receive(&open, Path::Mqtt), Outcome::Waiting);
        assert_eq!(s.receive(&open, Path::Tcp), Outcome::Applied { frame: "dante-01".into() });
        assert!(s.frames["dante-01"].closed.is_empty());
        assert_eq!(s.state_doc("dante-01").unwrap()["applied"], 2);
    }

    #[test]
    fn without_double_validation_the_tcp_copy_alone_applies_once() {
        let mut s = sim(false);
        let l = Line::parse("HQ,dante-01,C0,trunk,CLOSE,desk,U01,dante-01,HQ").unwrap();
        assert_eq!(s.receive(&l, Path::Tcp), Outcome::Applied { frame: "dante-01".into() });
        assert_eq!(s.receive(&l, Path::Mqtt), Outcome::Ignored);
        assert_eq!(s.frames["dante-01"].applied, 1);
    }

    #[test]
    fn a_port_the_frame_does_not_have_is_refused() {
        let mut s = sim(false);
        let l = Line::parse("HQ,dante-01,U99,x,CLOSE,y,U01,dante-01,HQ").unwrap();
        assert!(matches!(s.receive(&l, Path::Tcp), Outcome::Refused { .. }));
        let l = Line::parse("HQ,dante-01,C8,x,CLOSE,y,U01,dante-01,HQ").unwrap();
        assert!(matches!(s.receive(&l, Path::Tcp), Outcome::Refused { .. }));
        assert_eq!(s.frames["dante-01"].rejects, 2);
    }

    #[test]
    fn other_frames_and_checkins_are_ignored_and_end_to_end_lines_teach_names() {
        let mut s = sim(false);
        assert_eq!(s.receive(&Line::parse("HQ,sip-01,U00,a,CLOSE,b,U01,sip-01,HQ").unwrap(), Path::Tcp), Outcome::Ignored);
        assert_eq!(s.receive(&Line::checkin("HQ", "dante-01", "now", 0), Path::Tcp), Outcome::Ignored);
        let far = Line::parse("HQ,sip-03,U02,Sam,CLOSE,Andrey,U00,dante-01,HQ").unwrap();
        assert_eq!(s.receive(&far, Path::Tcp), Outcome::Noted);
        assert_eq!(s.frames["dante-01"].names["U00"], "Andrey");
        assert!(s.frames["dante-01"].closed.is_empty());
    }

    #[test]
    fn a_checkin_lists_every_closed_crosspoint_and_parses_back() {
        let mut s = sim(false);
        s.receive(&Line::parse("HQ,dante-01,U00,Andrey,CLOSE,Sam,U05,dante-01,HQ").unwrap(), Path::Tcp);
        let lines = s.checkin_lines("dante-01", "1793000000 @sim");
        assert_eq!(lines.len(), 2);
        assert!(lines[0].is_checkin() && lines[0].close);
        assert_eq!(Line::parse(&lines[1].render()).unwrap(), lines[1]);
        assert_eq!(s.announce("HQ", "now").frame, "dante-*");
        assert_eq!(s.state_doc("dante-01").unwrap()["checked_in_at"], "1793000000 @sim");
    }

    #[test]
    fn a_lone_copy_is_rejected_with_its_reason() {
        let mut s = ProtocolSim::new("dante", Duration::from_millis(0), true);
        s.host(&[FrameInfo { id: "dante-01".into(), protocol: "dante".into(), site: "HQ".into(), user_ports: 4, casters: 1 }]);
        let l = Line::parse("HQ,dante-01,U00,a,CLOSE,b,U01,dante-01,HQ").unwrap();
        assert_eq!(s.receive(&l, Path::Mqtt), Outcome::Waiting);
        std::thread::sleep(Duration::from_millis(5));
        let out = s.expire();
        assert_eq!(out.len(), 1);
        let (reason, line) = apkaudio_contracts::trunk::parse_reject(&out[0].1).unwrap();
        assert_eq!((reason.as_str(), line.as_str()), ("only via mqtt", l.render().as_str()));
    }

    #[test]
    fn hosting_follows_the_roster() {
        let mut s = sim(false);
        let info = FrameInfo { id: "dante-01".into(), protocol: "dante".into(), site: "HQ".into(), user_ports: 56, casters: 8 };
        assert!(s.host(std::slice::from_ref(&info)).changed.is_empty(), "the same roster changes no SimFrame");
        let moved = FrameInfo { site: "Annex".into(), ..info.clone() };
        assert_eq!(s.host(&[moved]).changed, vec!["dante-01".to_string()]);
        assert_eq!(s.host(&[]).gone, vec!["dante-01".to_string()]);
        assert!(s.frames.is_empty());
        assert_eq!(s.host(&[info]).changed, vec!["dante-01".to_string()], "a new frame is said");
    }
}
