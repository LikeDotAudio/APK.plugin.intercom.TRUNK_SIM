// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Which frames this container hosts — read off the bus, never written down.
//!
//! The caster plugin retains one Frame document per frame at
//! `trunk/Device/Frame/{frame}` (contracts/TRUNK.md); each names its
//! `protocol`, its `site` and how many user ports and casters it has. That is
//! the whole repertoire: a protocol is simulated here because the caster has
//! frames of it, narrowed only by `protocols` and `max_frames` in config.ini.
//! A zero-length retained payload is the caster erasing a frame.

use serde_json::Value;
use std::collections::BTreeMap;

/// What a simulator needs to know about one frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameInfo {
    pub id: String,
    pub protocol: String,
    pub site: String,
    pub user_ports: usize,
    pub casters: usize,
}

/// The frame id in `…/trunk/Device/Frame/{frame}`, or `None` for any other topic.
pub fn frame_of_topic(topic: &str) -> Option<String> {
    let (prefix, _) = apkaudio_contracts::trunk::frame_topic("x").ok()?;
    let head = prefix.strip_suffix('x')?;
    let id = topic.strip_prefix(head)?;
    (!id.is_empty() && !id.contains('/')).then(|| id.to_string())
}

/// `…/trunk/Device/Frame/+` — every frame document the caster retains.
pub fn frame_filter() -> String {
    let (one, _) = apkaudio_contracts::trunk::frame_topic("x").expect("a literal frame id is a segment");
    format!("{}+", one.strip_suffix('x').unwrap_or(&one))
}

/// One Frame document. `None` for a document that does not name what a
/// simulator needs (id, protocol, site, a positive port count).
pub fn parse_frame(payload: &[u8]) -> Option<FrameInfo> {
    let v: Value = serde_json::from_slice(payload).ok()?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let n = |k: &str| v.get(k).and_then(Value::as_u64).map(|n| n as usize);
    let info = FrameInfo {
        id: s("id")?,
        protocol: s("protocol")?,
        site: s("site")?,
        user_ports: n("user_ports")?,
        casters: n("casters").unwrap_or(0),
    };
    (info.user_ports > 0 && apkaudio_contracts::topics::is_segment(&info.protocol)).then_some(info)
}

/// `protocols` from config.ini: `*`, or a comma list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wanted {
    All,
    Only(Vec<String>),
}

impl Wanted {
    pub fn parse(text: &str) -> Result<Wanted, String> {
        let text = text.trim();
        if text == "*" {
            return Ok(Wanted::All);
        }
        let list: Vec<String> = text.split(',').map(|p| p.trim().to_ascii_lowercase()).filter(|p| !p.is_empty()).collect();
        if list.is_empty() {
            return Err("protocols is empty — `*` or a comma list".into());
        }
        Ok(Wanted::Only(list))
    }
    pub fn wants(&self, protocol: &str) -> bool {
        match self {
            Wanted::All => true,
            Wanted::Only(list) => list.iter().any(|p| p.eq_ignore_ascii_case(protocol)),
        }
    }
}

/// Every frame the caster has said, and the subset this container hosts.
#[derive(Debug, Default)]
pub struct Roster {
    frames: BTreeMap<String, FrameInfo>,
}

impl Roster {
    /// The caster said (or erased, with `None`) one frame. True when what a
    /// simulator needs changed: the caster rewrites a frame's document on every
    /// connection through it (live ports, last connection), and a rewrite that
    /// leaves protocol, site and ports alone must not re-host (ROAD-3457).
    pub fn set(&mut self, id: &str, info: Option<FrameInfo>) -> bool {
        match info {
            Some(f) => self.frames.insert(id.to_string(), f.clone()).as_ref() != Some(&f),
            None => self.frames.remove(id).is_some(),
        }
    }

    /// protocol → its hosted frames, in id order, at most `max_frames` each (0 = all).
    pub fn hosted(&self, wanted: &Wanted, max_frames: usize) -> BTreeMap<String, Vec<FrameInfo>> {
        let mut out: BTreeMap<String, Vec<FrameInfo>> = BTreeMap::new();
        for f in self.frames.values().filter(|f| wanted.wants(&f.protocol)) {
            let list = out.entry(f.protocol.clone()).or_default();
            if max_frames == 0 || list.len() < max_frames {
                list.push(f.clone());
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(id: &str, protocol: &str) -> Vec<u8> {
        format!(r#"{{"wire_version":1,"id":"{id}","protocol":"{protocol}","protocol_name":"x","family":"other","site":"HQ","user_ports":56,"casters":8}}"#).into_bytes()
    }

    #[test]
    fn the_protocol_set_is_read_off_the_retained_frames() {
        let mut r = Roster::default();
        for (id, p) in [("dante-01", "dante"), ("dante-02", "dante"), ("sip-01", "sip"), ("2-wire-01", "2-wire")] {
            r.set(id, parse_frame(&doc(id, p)));
        }
        let all = r.hosted(&Wanted::All, 0);
        assert_eq!(all.keys().cloned().collect::<Vec<_>>(), ["2-wire", "dante", "sip"]);
        assert_eq!(all["dante"].len(), 2);
        assert_eq!(all["dante"][0].user_ports, 56);

        let some = r.hosted(&Wanted::parse("Dante, sip").unwrap(), 1);
        assert_eq!(some.keys().cloned().collect::<Vec<_>>(), ["dante", "sip"]);
        assert_eq!(some["dante"].len(), 1, "max_frames caps each protocol");

        // The caster erasing a frame (zero-length retained) takes it away.
        r.set("sip-01", None);
        assert!(!r.hosted(&Wanted::All, 0).contains_key("sip"));
    }

    #[test]
    fn a_rewrite_that_changes_nothing_a_sim_needs_is_not_a_change() {
        let mut r = Roster::default();
        assert!(r.set("dante-01", parse_frame(&doc("dante-01", "dante"))), "a new frame");
        assert!(!r.set("dante-01", parse_frame(&doc("dante-01", "dante"))), "the same frame again");
        let busier = String::from_utf8(doc("dante-01", "dante")).unwrap().replace(r#""casters":8"#, r#""casters":8,"live_ports":{"U00":"Sam"}"#);
        assert!(!r.set("dante-01", parse_frame(busier.as_bytes())), "live ports are not the roster's business");
        let moved = String::from_utf8(doc("dante-01", "dante")).unwrap().replace("HQ", "Annex");
        assert!(r.set("dante-01", parse_frame(moved.as_bytes())), "a moved frame");
        assert!(r.set("dante-01", None) && !r.set("dante-01", None), "erased once");
    }

    #[test]
    fn a_document_missing_what_a_sim_needs_is_not_a_frame() {
        assert!(parse_frame(b"").is_none());
        assert!(parse_frame(br#"{"id":"a-01","site":"HQ","user_ports":4}"#).is_none(), "no protocol");
        assert!(parse_frame(br#"{"id":"a-01","protocol":"a","site":"HQ","user_ports":0}"#).is_none(), "no ports");
        assert!(parse_frame(br#"{"id":"a-01","protocol":"a b","site":"HQ","user_ports":4}"#).is_none(), "not a segment");
    }

    #[test]
    fn the_frame_id_comes_off_the_contracts_topic() {
        let (t, retained) = apkaudio_contracts::trunk::frame_topic("dante-01").unwrap();
        assert!(retained);
        assert_eq!(frame_of_topic(&t).as_deref(), Some("dante-01"));
        assert_eq!(frame_of_topic(&format!("{t}/x")), None);
        assert_eq!(frame_filter(), t.replace("dante-01", "+"));
        assert!(Wanted::parse(" , ").is_err());
    }
}
