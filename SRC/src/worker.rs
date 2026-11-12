// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! One protocol's simulator, on its own thread: its own Ward-Beck TCP session
//! to the caster (as each frame-sim container had), the MQTT twins handed in
//! by the agent's one broker session, and everything it says on the bus.
//!
//! The caster's accounting is per Ward-Beck session, so one session per
//! protocol keeps every protocol a separate remote there, exactly as the 28
//! frame-sim containers were.

use crate::roster::FrameInfo;
use crate::sim::{Outcome, ProtocolSim};
use crate::validate::Path;
use crate::voice::Voice;
use crate::{Settings, TOKEN};

use apk_plugin_runner::presence;
use apkaudio_contracts::device_publish::Sighting;
use apkaudio_contracts::trunk::{self, Batcher, Line};
use rumqttc::{Client, QoS};
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// What the agent hands a protocol's thread.
#[derive(Debug)]
pub enum Msg {
    /// Host exactly these frames. An empty list ends the thread.
    Host(Vec<FrameInfo>),
    /// The MQTT twins of one batch — `trunk_sim/{protocol}/Frames/line` (contracts
    /// 0.7.0, every frame's in order) or a 0.6.0 `…/Frame/{frame}/line`. Each is
    /// validated on its own.
    Mqtt(Vec<Line>),
}

/// How long a read waits before the thread looks at its mailbox again.
const POLL: Duration = Duration::from_millis(20);

struct Link {
    writer: TcpStream,
    reader: BufReader<TcpStream>,
    partial: String,
}

/// SimFrame state as a COALESCED restate (ROAD-3457, ROAD-3467). A frame's
/// retained state used to be published once per applied line: ≈3,500
/// documents a second with the fader at 60×; then once per dirty frame per
/// tick (≈500/s at a busy hour). Now a change only marks the frame dirty, and
/// a tick every `state_coalesce_ms` with anything dirty restates the WHOLE
/// protocol once — `trunk_sim/{protocol}/Frames/state`, every hosted frame's
/// latest SimFrame (contracts 0.7.0). The dirty mark stays until it is
/// flushed, so the final state is never lost: it goes out at the next tick.
#[derive(Debug)]
pub struct Restate {
    dirty: BTreeSet<String>,
    every: Duration,
    last: Instant,
}

impl Restate {
    pub fn new(every: Duration, now: Instant) -> Self {
        Restate { dirty: BTreeSet::new(), every, last: now }
    }

    /// This frame's SimFrame changed.
    pub fn mark(&mut self, frame: &str) {
        if !self.dirty.contains(frame) {
            self.dirty.insert(frame.to_string());
        }
    }

    /// The frame is no longer hosted: nothing to restate.
    pub fn forget(&mut self, frame: &str) {
        self.dirty.remove(frame);
    }

    /// At the tick, the frames to publish now (each once); before it, none.
    pub fn due(&mut self, now: Instant) -> Vec<String> {
        if now.saturating_duration_since(self.last) < self.every {
            return Vec::new();
        }
        self.last = now;
        std::mem::take(&mut self.dirty).into_iter().collect()
    }
}

/// The presence protocol is the token. Since contracts 0.5.0 (ROAD-3453)
/// `topics::is_device_id` admits `_`, so `trunk_sim:<protocol>` is a legal id.
pub const PRESENCE_PROTOCOL: &str = "trunk_sim";

/// The presence sighting for one protocol: its id is the protocol.
pub fn sighting(protocol: &str) -> Sighting {
    Sighting::new(PRESENCE_PROTOCOL, protocol)
        .class("Trunk-Caster frame simulator")
        .made_by("Trunk-Caster", "frame-sim")
        .notes("one protocol's simulated frames, speaking Ward-Beck lines to the caster")
}

/// `…/trunk_sim/Device/<protocol>` — the device prefix the panel book and presence link to.
pub fn device_prefix(protocol: &str) -> Option<String> {
    apkaudio_contracts::topics::protocols(TOKEN, &["Device", protocol]).ok()
}

fn when(host: &str) -> String {
    let s = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    format!("{s} @{host}")
}

pub fn run(protocol: String, inbox: Receiver<Msg>, client: Client, settings: Settings, host: String, voice: Option<Voice>) {
    let mut sim = ProtocolSim::new(&protocol, settings.validate, settings.double_validate);
    let mut link: Option<Link> = None;
    let mut next_try = Instant::now();
    let mut backoff = Duration::from_secs(1);
    let mut last_checkin = Instant::now();
    let mut last_restate = Instant::now() - settings.restate;
    let mut restate = Restate::new(settings.state_coalesce, Instant::now());
    // The acks, batched per PROTOCOL: (frame, line) entries on `…/Frames/ack`
    // (contracts 0.7.0, ROAD-3467).
    let mut acks: Acks = Batcher::new(settings.batch, settings.batch_max);
    // Frames whose 0.6.0 per-frame state this thread has erased already.
    let mut legacy_erased: BTreeSet<String> = BTreeSet::new();
    let caster = settings.caster.clone();
    println!("🎛️  [{TOKEN}] {protocol}: simulator started, caster {caster}");

    'run: loop {
        // ── the Ward-Beck session ────────────────────────────────────────
        if link.is_none() && Instant::now() >= next_try && !sim.frames.is_empty() {
            match connect(&caster) {
                Ok(mut l) => {
                    backoff = Duration::from_secs(1);
                    let site = sim.frames.values().next().map(|f| f.site.clone()).unwrap_or_default();
                    let mut lines = vec![sim.announce(&site, &when(&host))];
                    let ids: Vec<String> = sim.frames.keys().cloned().collect();
                    for id in &ids {
                        lines.extend(sim.checkin_lines(id, &when(&host)));
                    }
                    if send(&mut l.writer, &lines).is_ok() {
                        // A new session: the caster resends what is live.
                        if let Some(v) = &voice {
                            v.reset_calls(&protocol);
                        }
                        println!("🔗 [{TOKEN}] {protocol}: connected to {caster}, {} frames checked in", ids.len());
                        link = Some(l);
                        last_checkin = Instant::now();
                        for id in &ids {
                            restate.mark(id);
                        }
                    }
                }
                Err(e) => {
                    apk_plugin_runner::elog!(warn, "⚠️  [{TOKEN}] {protocol}: caster {caster} not reachable ({e}); retry in {backoff:?}");
                    next_try = Instant::now() + backoff;
                    backoff = (backoff * 2).min(Duration::from_secs(30));
                }
            }
        }

        let mut lost = false;
        if let Some(l) = link.as_mut() {
            loop {
                match l.reader.read_line(&mut l.partial) {
                    Ok(0) => {
                        lost = true;
                        break;
                    }
                    Ok(_) => {
                        let whole = std::mem::take(&mut l.partial);
                        let text = whole.trim();
                        if text.is_empty() {
                            continue;
                        }
                        // TRAFFIC, counted for the loopback telemetry
                        // (ROAD-3478): one line the caster sent down the
                        // Ward-Beck port, parseable or not.
                        apk_plugin_runner::loopback::packet_received();
                        match Line::parse(text) {
                            Ok(line) if line.is_checkin() => sim.adopt_checkin(&line),
                            Ok(line) => {
                                let out = sim.receive(&line, Path::Tcp);
                                if handle(&client, &mut sim, &mut restate, &mut acks, &line, out, Some(&mut l.writer), voice.as_ref()).is_err() {
                                    lost = true;
                                    break;
                                }
                            }
                            Err(e) => apk_plugin_runner::elog!(warn, "⚠️  [{TOKEN}] {protocol}: bad line ignored ({e}): {text}"),
                        }
                    }
                    // A timeout can land mid-line: what was read stays in `partial`.
                    Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => break,
                    Err(_) => {
                        lost = true;
                        break;
                    }
                }
            }
        }
        if lost {
            apk_plugin_runner::elog!(warn, "⚠️  [{TOKEN}] {protocol}: caster session ended; reconnecting");
            link = None;
            next_try = Instant::now() + backoff;
        }

        // ── the mailbox: the roster and the MQTT twins ───────────────────
        let first = if link.is_some() {
            match inbox.try_recv() {
                Ok(m) => Ok(m),
                Err(std::sync::mpsc::TryRecvError::Empty) => Err(RecvTimeoutError::Timeout),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Err(RecvTimeoutError::Disconnected),
            }
        } else {
            inbox.recv_timeout(POLL)
        };
        let mut next = Some(first);
        while let Some(got) = next.take() {
            match got {
                Ok(Msg::Host(frames)) => {
                    if frames.is_empty() {
                        break 'run;
                    }
                    let hosted = sim.host(&frames);
                    for gone in &hosted.gone {
                        restate.forget(gone);
                    }
                    // Only a new frame, or one whose site moved, has a different SimFrame;
                    // a frame that left changes the protocol document too.
                    for id in &hosted.changed {
                        restate.mark(id);
                        // A 0.6.0 sim retained `…/Frame/{frame}/state`: erase it once,
                        // so no stale per-frame document outlives the upgrade.
                        if legacy_erased.insert(id.clone()) {
                            erase_state(&client, &protocol, id);
                        }
                    }
                    if !hosted.gone.is_empty() {
                        if sim.frames.is_empty() {
                            erase_protocol_state(&client, &protocol);
                        } else if let Some(any) = sim.frames.keys().next().cloned() {
                            restate.mark(&any);
                        }
                    }
                    if let Some(v) = &voice {
                        let ids: Vec<(String, String)> = sim.frames.iter().map(|(id, f)| (id.clone(), f.site.clone())).collect();
                        v.host(&protocol, &ids);
                    }
                }
                Ok(Msg::Mqtt(lines)) => {
                    for line in &lines {
                        let out = sim.receive(line, Path::Mqtt);
                        let writer = link.as_mut().map(|l| &mut l.writer);
                        if handle(&client, &mut sim, &mut restate, &mut acks, line, out, writer, voice.as_ref()).is_err() {
                            link = None;
                        }
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break 'run,
            }
            next = match inbox.try_recv() {
                Ok(m) => Some(Ok(m)),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Err(RecvTimeoutError::Disconnected)),
            };
        }

        for (frame, payload) in sim.expire() {
            if let Ok((t, r)) = trunk::reject_topic(&protocol, &frame) {
                apk_plugin_runner::loopback::published(client.try_publish(t, QoS::AtLeastOnce, r, payload).is_ok());
            }
            restate.mark(&frame);
        }

        // ── the acks whose batch is due (ROAD-3457) ──────────────────────
        for (topic, batch) in acks.due(Instant::now()) {
            publish_acks(&client, topic, batch);
        }

        // ── the coalesced SimFrame restate, the whole protocol (ROAD-3467) ─
        if !restate.due(Instant::now()).is_empty() {
            publish_state(&client, &sim);
        }

        // ── the periodic check-in, as frame-sim ──────────────────────────
        if last_checkin.elapsed() >= settings.checkin {
            last_checkin = Instant::now();
            if let Some(l) = link.as_mut() {
                let ids: Vec<String> = sim.frames.keys().cloned().collect();
                let mut lines = Vec::new();
                for id in &ids {
                    lines.extend(sim.checkin_lines(id, &when(&host)));
                }
                if send(&mut l.writer, &lines).is_err() {
                    link = None;
                } else {
                    for id in &ids {
                        restate.mark(id);
                    }
                }
            }
        }

        // ── the device, its panel and its presence ───────────────────────
        if last_restate.elapsed() >= settings.restate {
            last_restate = Instant::now();
            let status = if link.is_some() { "connected" } else { "connecting" };
            if let Some(prefix) = device_prefix(&protocol) {
                for (field, value) in sim.device_fields(status, &caster) {
                    apk_plugin_runner::loopback::published(client.try_publish(format!("{prefix}/{field}"), QoS::AtMostOnce, false, value).is_ok());
                }
                presence::seen(&sighting(&protocol), Some(&prefix));
            }
        }
    }

    // The protocol left the roster: the last acks go, then erase what it
    // retained and say it departed.
    for (topic, batch) in acks.drain() {
        publish_acks(&client, topic, batch);
    }
    erase_protocol_state(&client, &protocol);
    presence::gone(&sighting(&protocol).device_id());
    if let Some(v) = &voice {
        v.host(&protocol, &[]);
    }
    println!("⏹️  [{TOKEN}] {protocol}: no frames to host; simulator stopped");
}

fn connect(caster: &str) -> std::io::Result<Link> {
    let addr = caster
        .to_socket_addrs()?
        .next()
        .ok_or_else(|| std::io::Error::other(format!("{caster} resolves to nothing")))?;
    let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3))?;
    stream.set_read_timeout(Some(POLL))?;
    let writer = stream.try_clone()?;
    Ok(Link { writer, reader: BufReader::new(stream), partial: String::new() })
}

fn send(writer: &mut TcpStream, lines: &[Line]) -> std::io::Result<()> {
    for l in lines {
        writeln!(writer, "{}", l.render())?;
    }
    writer.flush()
}

/// The ack batches: per protocol topic, `(frame, applied line)` entries.
pub type Acks = Batcher<(String, String)>;

/// What an outcome says: an applied line is echoed on TCP (speaking as a
/// crosspoint) and acked, under its frame, into the protocol's `…/Frames/ack`
/// batch (published when the batch is due or full); a refused one is reported
/// on its frame's `…/reject` at once.
#[allow(clippy::too_many_arguments)]
fn handle(client: &Client, sim: &mut ProtocolSim, restate: &mut Restate, acks: &mut Acks, line: &Line, out: Outcome, writer: Option<&mut TcpStream>, voice: Option<&Voice>) -> std::io::Result<()> {
    let protocol = sim.protocol.clone();
    match out {
        Outcome::Applied { frame } => {
            if let Some(w) = writer {
                send(w, std::slice::from_ref(line))?;
            }
            if let Ok((t, _)) = trunk::protocol_ack_topic(&protocol)
                && let Some((t, full)) = acks.push(&t, (frame.clone(), line.render()), Instant::now())
            {
                publish_acks(client, t, full);
            }
            restate.mark(&frame);
        }
        Outcome::Refused { frame, reason } => {
            if let Ok((t, r)) = trunk::reject_topic(&protocol, &frame) {
                apk_plugin_runner::loopback::published(client.try_publish(t, QoS::AtLeastOnce, r, trunk::render_reject(&reason, &line.render())).is_ok());
            }
            restate.mark(&frame);
        }
        // An end-to-end line through a frame of ours: its voice starts (CLOSE)
        // or stops (OPEN) saying the connection.
        Outcome::Noted => {
            if let Some(v) = voice {
                v.on_line(line);
            }
        }
        Outcome::Ignored | Outcome::Waiting => {}
    }
    Ok(())
}

/// One `…/Frames/ack` message: the protocol's applied lines, per frame,
/// `{"acks": {"<frame>": [...]}}`.
fn publish_acks(client: &Client, topic: String, batch: Vec<(String, String)>) {
    if !batch.is_empty() {
        apk_plugin_runner::loopback::published(client.try_publish(topic, QoS::AtLeastOnce, false, trunk::render_protocol_ack_batch(&trunk::by_frame(batch))).is_ok());
    }
}

/// The protocol's `…/Frames/state` document: every hosted frame's SimFrame.
pub fn protocol_state(sim: &ProtocolSim) -> Option<String> {
    let frames: std::collections::BTreeMap<String, serde_json::Value> = sim.frames.keys().filter_map(|id| sim.state_doc(id).map(|d| (id.clone(), d))).collect();
    (!frames.is_empty()).then(|| trunk::render_protocol_state(&sim.protocol, &frames))
}

fn publish_state(client: &Client, sim: &ProtocolSim) {
    let (Some(doc), Ok((t, r))) = (protocol_state(sim), trunk::protocol_state_topic(&sim.protocol)) else { return };
    apk_plugin_runner::loopback::published(client.try_publish(t, QoS::AtLeastOnce, r, doc).is_ok());
}

fn erase_protocol_state(client: &Client, protocol: &str) {
    if let Ok((t, _)) = trunk::protocol_state_topic(protocol) {
        apk_plugin_runner::loopback::published(client.try_publish(t, QoS::AtLeastOnce, true, Vec::<u8>::new()).is_ok());
    }
}

/// Erase a frame's 0.6.0 `…/Frame/{frame}/state` (read for one release; never written now).
fn erase_state(client: &Client, protocol: &str, frame: &str) {
    if let Ok((t, _)) = trunk::sim_frame_topic(protocol, frame) {
        apk_plugin_runner::loopback::published(client.try_publish(t, QoS::AtLeastOnce, true, Vec::<u8>::new()).is_ok());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_protocol_is_a_device_presence_can_track() {
        for p in ["dante", "2-wire", "smpte-2110"] {
            let id = sighting(p).device_id();
            assert!(apkaudio_contracts::topics::is_device_id(&id), "{id}");
            assert!(apkaudio_contracts::topics::discovery(PRESENCE_PROTOCOL, &id).is_ok());
        }
        assert!(device_prefix("dante").unwrap().ends_with("/trunk_sim/Device/dante"));
    }

    /// ROAD-3457 / ROAD-3467: N twins arriving in ONE batch are each validated
    /// against their TCP copy and each applied, exactly as N single twins were,
    /// and their N acks leave as ONE `…/Frames/ack` message, under their frame, in order.
    #[test]
    fn a_batch_of_twins_is_validated_line_by_line_and_acked_as_one_batch() {
        use crate::roster::FrameInfo;
        let frame = FrameInfo { id: "dante-01".into(), protocol: "dante".into(), site: "HQ".into(), user_ports: 56, casters: 8 };
        let n = 40usize;
        let lines: Vec<Line> = (0..n)
            .map(|i| Line::parse(&format!("HQ,dante-01,U{:02},A{i},{},B{i},U{:02},dante-01,HQ", i, if i % 3 == 2 { "OPEN" } else { "CLOSE" }, i + 1)).unwrap())
            .collect();
        // The reference: one MQTT twin per message, as 0.5.0 did.
        let mut single = ProtocolSim::new("dante", Duration::from_secs(3), true);
        single.host(std::slice::from_ref(&frame));
        let single_out: Vec<Outcome> = lines
            .iter()
            .map(|l| {
                assert_eq!(single.receive(l, Path::Tcp), Outcome::Waiting);
                single.receive(l, Path::Mqtt)
            })
            .collect();
        // Batched: TCP copies first, then the one batch the caster published.
        let mut sim = ProtocolSim::new("dante", Duration::from_secs(3), true);
        sim.host(std::slice::from_ref(&frame));
        for l in &lines {
            assert_eq!(sim.receive(l, Path::Tcp), Outcome::Waiting);
        }
        let texts: Vec<String> = lines.iter().map(Line::render).collect();
        let twins = crate::twins(trunk::render_line_batch(&texts).as_bytes()).unwrap();
        assert_eq!(twins, lines, "the batch carries every line, in order");
        let (client, _connection) = rumqttc::Client::new(rumqttc::MqttOptions::new("t", "127.0.0.1", 1), 4 * n);
        let t0 = Instant::now();
        let mut acks: Acks = Batcher::new(Duration::from_millis(100), 200);
        let mut restate = Restate::new(Duration::from_secs(1), t0);
        let mut batch_out = Vec::new();
        for l in &twins {
            let out = sim.receive(l, Path::Mqtt);
            batch_out.push(out.clone());
            handle(&client, &mut sim, &mut restate, &mut acks, l, out, None, None).unwrap();
        }
        assert_eq!(batch_out, single_out, "per-line validation results unchanged");
        assert!(batch_out.iter().all(|o| matches!(o, Outcome::Applied { .. })));
        assert_eq!(sim.state_doc("dante-01"), single.state_doc("dante-01"), "the same frame state");
        assert_eq!(acks.pending(), n, "nothing published before the window");
        let out = acks.drain();
        assert_eq!(out.len(), 1, "one ack message for {n} applied lines");
        let (topic, batch) = &out[0];
        assert_eq!(topic, &trunk::protocol_ack_topic("dante").unwrap().0);
        let back = trunk::parse_protocol_ack_batch(&trunk::render_protocol_ack_batch(&trunk::by_frame(batch.clone()))).unwrap();
        assert_eq!(back.len(), 1, "every ack under its one frame");
        assert_eq!(back["dante-01"], texts, "one ack per line, in order");
        // A twin batch holding a check-in and a broken entry: those are skipped, the rest kept.
        let mixed = trunk::render_line_batch(&["HQ,dante-01,CHECKIN,now,OPEN,0 crosspoints,0,dante-01,HQ".into(), "not,a,line".into(), texts[0].clone()]);
        assert_eq!(crate::twins(mixed.as_bytes()).unwrap(), vec![lines[0].clone()]);
        assert!(crate::twins(b"{\"lines\":[]}").is_err());
    }

    /// ROAD-3467 / contracts 0.7.0: twins for TWO frames arrive in one
    /// `…/Frames/line` message, each is validated and applied as before, their
    /// acks leave as ONE `…/Frames/ack` message carrying both frames, and the
    /// state is ONE `…/Frames/state` document holding every hosted frame.
    #[test]
    fn a_protocols_frames_share_one_line_one_ack_and_one_state_message() {
        use crate::roster::FrameInfo;
        let frames: Vec<FrameInfo> = ["dante-01", "dante-02", "dante-03"]
            .iter()
            .map(|id| FrameInfo { id: id.to_string(), protocol: "dante".into(), site: "HQ".into(), user_ports: 56, casters: 8 })
            .collect();
        let mut sim = ProtocolSim::new("dante", Duration::from_secs(3), true);
        sim.host(&frames);
        let mk = |f: &str, i: usize| Line::parse(&format!("HQ,{f},U{i:02},A{i},CLOSE,B{i},U{:02},{f},HQ", i + 1)).unwrap();
        let by: std::collections::BTreeMap<String, Vec<String>> =
            [("dante-01".to_string(), (0..3).map(|i| mk("dante-01", i).render()).collect()), ("dante-02".to_string(), vec![mk("dante-02", 7).render()])].into();
        for texts in by.values() {
            for t in texts {
                assert_eq!(sim.receive(&Line::parse(t).unwrap(), Path::Tcp), Outcome::Waiting);
            }
        }
        let twins = crate::protocol_twins(trunk::render_protocol_line_batch(&by).as_bytes()).unwrap();
        assert_eq!(twins.len(), 4, "every frame's twins, from one message");
        let (client, _connection) = rumqttc::Client::new(rumqttc::MqttOptions::new("t", "127.0.0.1", 1), 16);
        let mut acks: Acks = Batcher::new(Duration::from_millis(100), 200);
        let mut restate = Restate::new(Duration::from_secs(1), Instant::now());
        for l in &twins {
            let out = sim.receive(l, Path::Mqtt);
            assert!(matches!(out, Outcome::Applied { .. }), "{out:?}");
            handle(&client, &mut sim, &mut restate, &mut acks, l, out, None, None).unwrap();
        }
        let out = acks.drain();
        assert_eq!(out.len(), 1, "one ack message for the protocol");
        let back = trunk::parse_protocol_ack_batch(&trunk::render_protocol_ack_batch(&trunk::by_frame(out[0].1.clone()))).unwrap();
        assert_eq!(back, by, "each ack under its frame, each frame's in order");
        let (protocol, states) = trunk::parse_protocol_state(&protocol_state(&sim).unwrap()).unwrap();
        assert_eq!(protocol, "dante");
        assert_eq!(states.keys().cloned().collect::<Vec<_>>(), vec!["dante-01", "dante-02", "dante-03"], "every hosted frame, the idle one too");
        assert_eq!(states["dante-01"], sim.state_doc("dante-01").unwrap(), "each entry is the frame's SimFrame");
        assert_eq!(states["dante-01"]["closed"].as_array().unwrap().len(), 3);
        assert!(protocol_state(&ProtocolSim::new("sip", Duration::from_secs(3), true)).is_none(), "nothing hosted: no document (it is erased)");
    }

    /// ROAD-3457: N lines applied inside one window are ONE state publish
    /// carrying the latest state; a change after the window is a second.
    #[test]
    fn simframe_state_is_coalesced_to_one_publish_a_window() {
        use crate::roster::FrameInfo;
        let mut sim = ProtocolSim::new("dante", Duration::from_secs(3), false);
        sim.host(&[FrameInfo { id: "dante-01".into(), protocol: "dante".into(), site: "HQ".into(), user_ports: 56, casters: 8 }]);
        let t0 = Instant::now();
        let mut restate = Restate::new(Duration::from_secs(1), t0);
        let mut published: Vec<serde_json::Value> = Vec::new();
        let tick = |restate: &mut Restate, sim: &ProtocolSim, at: Duration, out: &mut Vec<serde_json::Value>| {
            for id in restate.due(t0 + at) {
                out.push(sim.state_doc(&id).unwrap());
            }
        };
        // 100 lines across the first 900 ms (alternating CLOSE / OPEN, ending closed).
        let close = Line::parse("HQ,dante-01,U00,Andrey,CLOSE,Sam,U05,dante-01,HQ").unwrap();
        for n in 0..100u64 {
            let l = if n % 2 == 0 { close.clone() } else { close.flipped() };
            if let Outcome::Applied { frame } = sim.receive(&l, Path::Tcp) {
                restate.mark(&frame);
            }
            tick(&mut restate, &sim, Duration::from_millis(n * 9), &mut published);
        }
        assert!(published.is_empty(), "nothing before the window closes");
        let last = close.clone();
        sim.receive(&last, Path::Tcp);
        restate.mark("dante-01");
        tick(&mut restate, &sim, Duration::from_millis(1000), &mut published);
        assert_eq!(published.len(), 1, "one publish for 101 applied lines");
        assert_eq!(published[0]["applied"], 101, "the latest state wins");
        assert_eq!(published[0]["closed"].as_array().unwrap().len(), 1);
        tick(&mut restate, &sim, Duration::from_millis(2500), &mut published);
        assert_eq!(published.len(), 1, "nothing dirty, nothing said");
        // A change after the window: a second publish, at the next tick.
        sim.receive(&close.flipped(), Path::Tcp);
        restate.mark("dante-01");
        tick(&mut restate, &sim, Duration::from_millis(2600), &mut published);
        assert_eq!(published.len(), 1, "the tick at 2.5 s opened a new window");
        tick(&mut restate, &sim, Duration::from_millis(3500), &mut published);
        assert_eq!(published.len(), 2);
        assert_eq!(published[1]["applied"], 102);
        assert!(published[1]["closed"].as_array().unwrap().is_empty(), "the final state is not lost");
        // A frame that left the roster is not restated.
        restate.mark("dante-01");
        restate.forget("dante-01");
        assert!(restate.due(t0 + Duration::from_secs(10)).is_empty());
    }
}
