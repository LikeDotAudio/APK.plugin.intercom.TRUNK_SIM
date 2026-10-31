// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Which frames this container hosts — read off the bus, never written down.
//!
//! The caster plugin retains one document per frame at `trunk/Frame/{frame}`
//! (contracts 0.8.0, TRUNK.md): its `device` names the frame's `protocol`, its
//! `site` and how many user ports and casters it has. That is the whole
//! repertoire: a protocol is simulated here because the caster has frames of
//! it, narrowed only by `protocols` and `max_frames` in config.ini. A
//! zero-length retained payload is the caster erasing a frame, and a document
//! without a `device` (a far frame that only anchors trunks) is not one to host.
//!
//! A 0.7.0 caster said the same at `trunk/Device/Frame/{frame}` (the Frame
//! document bare); that is read for one release, and ignored once any 0.8.0
//! document was heard — a 0.8.0 caster erases those old documents on start,
//! and their erasure must not take a frame away.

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

/// The frame id in `…/trunk/Frame/{frame}` (contracts 0.8.0), or `None`.
pub fn frame_of_topic(topic: &str) -> Option<String> {
    apkaudio_contracts::trunk::parse_frame_doc_topic(topic)
}

/// `…/trunk/Frame/+` — every per-frame document the caster retains.
pub fn frame_filter() -> String {
    let (one, _) = apkaudio_contracts::trunk::frame_doc_topic("x").expect("a literal frame id is a segment");
    format!("{}+", one.strip_suffix('x').unwrap_or(&one))
}

/// The frame id in a 0.7.0 `…/trunk/Device/Frame/{frame}`, or `None` (read for one release).
pub fn legacy_frame_of_topic(topic: &str) -> Option<String> {
    let (prefix, _) = apkaudio_contracts::trunk::frame_topic("x").ok()?;
    let head = prefix.strip_suffix('x')?;
    let id = topic.strip_prefix(head)?;
    (!id.is_empty() && !id.contains('/')).then(|| id.to_string())
}

/// `…/trunk/Device/Frame/+` — a 0.7.0 caster's frame documents (read for one release).
pub fn legacy_frame_filter() -> String {
    let (one, _) = apkaudio_contracts::trunk::frame_topic("x").expect("a literal frame id is a segment");
    format!("{}+", one.strip_suffix('x').unwrap_or(&one))
}

/// The `device` of one `trunk/Frame/{frame}` document, as [`parse_frame`] reads
/// it. Only the device is decoded: the trunks, connections and crosspoints
/// beside it (most of the bytes, restated up to once a second per frame) are
/// skipped unparsed. `None` for an erase, a document of another frame, or one
/// with no device.
pub fn parse_frame_doc(frame: &str, payload: &[u8]) -> Option<FrameInfo> {
    #[derive(serde::Deserialize)]
    struct Head {
        frame: String,
        #[serde(default)]
        device: Option<Value>,
    }
    // Unknown fields (trunks, connections, crosspoints) are skipped by serde, never built.
    let head: Head = serde_json::from_slice(payload).ok()?;
    if head.frame != frame {
        return None;
    }
    frame_info(&head.device?).filter(|f| f.id == frame)
}

/// One Frame document. `None` for a document that does not name what a
/// simulator needs (id, protocol, site, a positive port count).
pub fn parse_frame(payload: &[u8]) -> Option<FrameInfo> {
    frame_info(&serde_json::from_slice(payload).ok()?)
}

fn frame_info(v: &Value) -> Option<FrameInfo> {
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
    /// What a 0.7.0 caster said on `Device/Frame/+`, used until a 0.8.0 document is heard.
    legacy: BTreeMap<String, FrameInfo>,
    folded: bool,
}

fn put(map: &mut BTreeMap<String, FrameInfo>, id: &str, info: Option<FrameInfo>) -> bool {
    match info {
        Some(f) => map.insert(id.to_string(), f.clone()).as_ref() != Some(&f),
        None => map.remove(id).is_some(),
    }
}

impl Roster {
    /// The caster said (or erased, with `None`) one frame. True when what a
    /// simulator needs changed: the caster rewrites a frame's document on every
    /// connection through it (live ports, last connection), and a rewrite that
    /// leaves protocol, site and ports alone must not re-host (ROAD-3457).
    pub fn set(&mut self, id: &str, info: Option<FrameInfo>) -> bool {
        let changed = put(&mut self.frames, id, info);
        if !self.folded && !self.frames.is_empty() {
            // The first 0.8.0 word: the 0.7.0 roster steps aside. A change is
            // what the hosted set moved from (the 0.7.0 roster) to (the 0.8.0
            // one); the rest of the caster's replay fills it within a moment.
            self.folded = true;
            let was = std::mem::take(&mut self.legacy);
            return was != self.frames;
        }
        changed && self.folded
    }

    /// A 0.7.0 caster's `Device/Frame/{frame}` (read for one release): ignored
    /// once a 0.8.0 document was heard.
    pub fn set_legacy(&mut self, id: &str, info: Option<FrameInfo>) -> bool {
        !self.folded && put(&mut self.legacy, id, info)
    }

    fn current(&self) -> &BTreeMap<String, FrameInfo> {
        if self.folded { &self.frames } else { &self.legacy }
    }

    /// protocol → its hosted frames, in id order, at most `max_frames` each (0 = all).
    pub fn hosted(&self, wanted: &Wanted, max_frames: usize) -> BTreeMap<String, Vec<FrameInfo>> {
        let mut out: BTreeMap<String, Vec<FrameInfo>> = BTreeMap::new();
        for f in self.current().values().filter(|f| wanted.wants(&f.protocol)) {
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
        let (t, retained) = apkaudio_contracts::trunk::frame_doc_topic("dante-01").unwrap();
        assert!(retained);
        assert_eq!(frame_of_topic(&t).as_deref(), Some("dante-01"));
        assert_eq!(frame_of_topic(&format!("{t}/x")), None);
        assert_eq!(frame_filter(), t.replace("dante-01", "+"));
        let (old, _) = apkaudio_contracts::trunk::frame_topic("dante-01").unwrap();
        assert_eq!(frame_of_topic(&old), None, "the 0.7.0 topic is not the 0.8.0 one");
        assert_eq!(legacy_frame_of_topic(&old).as_deref(), Some("dante-01"));
        assert_eq!(legacy_frame_filter(), old.replace("dante-01", "+"));
        assert!(Wanted::parse(" , ").is_err());
    }

    fn folded(id: &str, protocol: &str) -> Vec<u8> {
        let device: serde_json::Value = serde_json::from_slice(&doc(id, protocol)).unwrap();
        let d = apkaudio_contracts::trunk::FrameDoc { frame: id.into(), device: Some(device), ..Default::default() };
        apkaudio_contracts::trunk::render_frame_doc(&d).into_bytes()
    }

    #[test]
    fn the_roster_reads_the_device_of_each_folded_frame_document() {
        assert_eq!(parse_frame_doc("dante-01", &folded("dante-01", "dante")).map(|f| f.user_ports), Some(56));
        assert!(parse_frame_doc("dante-02", &folded("dante-01", "dante")).is_none(), "filed under another frame");
        let far = br#"{"wire_version":1,"frame":"far-01","trunks":{"trunk-00001":{"id":"trunk-00001","a_frame":"far-01"}},"connections":{}}"#;
        assert!(parse_frame_doc("far-01", far).is_none(), "no device: not a frame to host");
        assert!(parse_frame_doc("dante-01", b"").is_none());
    }

    #[test]
    fn a_0_7_0_roster_steps_aside_once_a_folded_document_is_heard() {
        let mut r = Roster::default();
        assert!(r.set_legacy("dante-01", parse_frame(&doc("dante-01", "dante"))));
        assert_eq!(r.hosted(&Wanted::All, 0)["dante"].len(), 1, "a 0.7.0 caster alone still hosts");
        assert!(!r.set("dante-01", parse_frame_doc("dante-01", &folded("dante-01", "dante"))), "the same frame, newly folded: nothing to re-host");
        // The 0.8.0 caster erases its old documents: that takes nothing away.
        assert!(!r.set_legacy("dante-01", None));
        assert_eq!(r.hosted(&Wanted::All, 0)["dante"].len(), 1);
        assert!(r.set("sip-01", parse_frame_doc("sip-01", &folded("sip-01", "sip"))));
        assert!(r.set("dante-01", None) && !r.hosted(&Wanted::All, 0).contains_key("dante"));
    }
}
