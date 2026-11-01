// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The frames' voices (ROAD-3453), ported from frame-sim's `voice.rs`
//! (INTERCOM.Caster `SRC/TRUNK-SIMULATOR/frame-sim/src/voice.rs`, the reference).
//!
//! Every hosted frame has its own speaker, and they all talk at once. A frame
//! says what it is (frame, site, country, continent, airport, protocol,
//! simulator) when it is first hosted; then, for as long as it carries a
//! connection, says its connections over and over, from and to, round robin.
//! A frame with no connection is silent, so the voice traffic is the real load
//! of the calls: the caster meters it as the bandwidth simulation and puts the
//! recordings back together (PLUGIN.TRUNK_CASTER `voices.rs`).
//!
//! Speech comes from `espeak-ng` in the accent of the frame's country (a tone
//! sketch of the words when it is missing). Each saying is cut twice, into
//! 1-second and 5-second chunks ([`crate::voice_wire::cut`]), and both cuts go
//! out at the same time, each chunk as its audio has played, on
//! `trunk_sim/{protocol}/Frame/{frame}/voice1|voice5` — over a broker
//! connection of the voice's own, so the voice never queues behind the
//! crosspoint lines. `voice_faults` of the chunks are damaged or dropped on the
//! way out, so the caster's correction from the other cut has work to do.
//!
//! WHAT CHANGED FROM frame-sim. Sites (country, continent) come from the
//! caster's retained `trunk/Site/{slug}` documents, not an HTTP GET of
//! `/api/sites`. Both cuts of one saying are sent by ONE thread, merged by due
//! time, not one thread per cut (a container hosts every protocol's frames, so
//! threads are counted per frame, not per cut). Synthesis runs at most
//! `voice_synth_parallel` espeak-ng processes at a time. The newest WAV per
//! frame is not written to disk: the caster keeps the recordings.

use crate::places::{Places, airport_of};
use crate::voice_wire::{self as wire, Chunk, RATE};
use apkaudio_contracts::trunk::Line;
use rumqttc::{Client, MqttOptions, QoS};
use std::collections::{BTreeMap, HashMap};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The voice's tunables, from `[trunk_sim]` in config.ini (`Settings`).
#[derive(Debug, Clone, PartialEq)]
pub struct VoiceSettings {
    /// Share of chunks damaged or dropped on the way out (half each).
    pub faults: f64,
    /// Sending pace: 1.0 = each chunk as its audio has played; 2.0 = half speed.
    pub pace: f64,
    /// The breath between two sayings of one frame.
    pub gap: Duration,
    /// espeak-ng processes allowed at once.
    pub synth_parallel: usize,
}

/// What the voice has done, for `incoming/detail`.
#[derive(Debug, Default)]
pub struct Stats {
    pub chunks: AtomicU64,
    pub bytes: AtomicU64,
    pub dropped: AtomicU64,
    pub damaged: AtomicU64,
    pub sayings: AtomicU64,
}

/// One frame's speaker: what it has left to say.
#[derive(Debug, Default)]
struct Speaker {
    protocol: String,
    site: String,
    ident: Option<String>,
    /// Live connections, by the port they come in on.
    calls: BTreeMap<String, String>,
    /// Round robin over `calls`.
    turn: usize,
}

/// Synthesised sayings, by (accent, text): made once and kept.
type Said = HashMap<(String, String), Arc<Vec<i16>>>;

struct Shared {
    speakers: Mutex<BTreeMap<String, Speaker>>,
    wake: Condvar,
    places: Mutex<Places>,
    said: Mutex<Said>,
    synth_slots: Mutex<usize>,
    synth_free: Condvar,
    stats: Stats,
}

#[derive(Clone)]
pub struct Voice {
    host: String,
    settings: VoiceSettings,
    client: Option<Client>,
    espeak: bool,
    shared: Arc<Shared>,
}

impl Voice {
    /// The voice and its own broker connection (`apkaudio-trunk_sim-voice-…`).
    pub fn start(settings: VoiceSettings, mqtt_host: &str, mqtt_port: u16, host: &str) -> Voice {
        let mut options = MqttOptions::new(format!("apkaudio-trunk_sim-voice-{}", std::process::id()), mqtt_host, mqtt_port);
        options.set_keep_alive(Duration::from_secs(30));
        options.set_max_packet_size(1 << 20, 1 << 20);
        if let Some((user, pass)) = apkaudio_contracts::broker_auth::credentials() {
            options.set_credentials(user, pass);
        }
        let (client, mut connection) = Client::new(options, 4096);
        thread::spawn(move || {
            apkaudio_contracts::broker_backoff::drain(
                crate::TOKEN,
                connection.iter(),
                |e| matches!(e, rumqttc::ConnectionError::ConnectionRefused(_)),
                |_| {},
            );
        });
        let mut v = Voice::offline(settings, host);
        v.client = Some(client);
        println!(
            "🗣️  [{}] voice: a speaker per frame, all at once; espeak-ng {}; {:.0}% of chunks damaged or dropped in transit",
            crate::TOKEN,
            if v.espeak { "found" } else { "missing (tones)" },
            v.settings.faults * 100.0
        );
        v
    }

    /// A voice with no broker connection: it synthesises and paces, and sends
    /// nothing. For tests and `apk-trunk_sim --voice-sample`.
    pub fn offline(settings: VoiceSettings, host: &str) -> Voice {
        let slots = settings.synth_parallel.max(1);
        Voice {
            host: host.to_string(),
            settings,
            client: None,
            espeak: espeak_ok(),
            shared: Arc::new(Shared {
                speakers: Mutex::new(BTreeMap::new()),
                wake: Condvar::new(),
                places: Mutex::new(Places::default()),
                said: Mutex::new(HashMap::new()),
                synth_slots: Mutex::new(slots),
                synth_free: Condvar::new(),
                stats: Stats::default(),
            }),
        }
    }

    pub fn espeak(&self) -> bool {
        self.espeak
    }

    pub fn stats(&self) -> &Stats {
        &self.shared.stats
    }

    fn speakers(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Speaker>> {
        self.shared.speakers.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A retained `trunk/Site/{slug}` document (empty = erased).
    pub fn set_site(&self, slug: &str, payload: &[u8]) {
        self.shared.places.lock().unwrap_or_else(|e| e.into_inner()).set(slug, payload);
    }

    /// (frames hosted, frames carrying a connection) right now.
    pub fn talking(&self) -> (usize, usize) {
        let sp = self.speakers();
        (sp.len(), sp.values().filter(|s| !s.calls.is_empty()).count())
    }

    /// The frames `protocol` hosts now: each new one gets a speaker, which
    /// first says what it is; a frame no longer hosted falls silent.
    pub fn host(&self, protocol: &str, frames: &[(String, String)]) {
        let mut sp = self.speakers();
        sp.retain(|id, s| s.protocol != protocol || frames.iter().any(|(f, _)| f == id));
        let mut started = Vec::new();
        for (frame, site) in frames {
            if let Some(s) = sp.get_mut(frame) {
                s.site = site.clone();
                continue;
            }
            let place = self.shared.places.lock().unwrap_or_else(|e| e.into_inner()).of(site);
            let ident = ident_text(frame, site, &place.country, &place.continent, protocol, &self.host);
            sp.insert(frame.clone(), Speaker { protocol: protocol.into(), site: site.clone(), ident: Some(ident), ..Default::default() });
            started.push(frame.clone());
        }
        drop(sp);
        for frame in started {
            let me = self.clone();
            thread::spawn(move || me.speak_for(&frame));
        }
    }

    /// An end-to-end line through a frame of ours: a CLOSE starts saying the
    /// connection from that end, an OPEN stops it. frame-sim's rule: either
    /// end may be ours, and the caster sends the line to both.
    pub fn on_line(&self, l: &Line) {
        if l.is_local() || l.is_checkin() {
            return;
        }
        let ends = [
            (&l.frame, &l.site, &l.input, &l.input_name, &l.out_frame, &l.out_site, &l.output, &l.output_name),
            (&l.out_frame, &l.out_site, &l.output, &l.output_name, &l.frame, &l.site, &l.input, &l.input_name),
        ];
        let mut sp = self.speakers();
        let mut changed = false;
        for (frame, site, port, name, far, far_site, far_port, far_name) in ends {
            let Some(s) = sp.get_mut(frame.as_str()) else { continue };
            if l.close {
                let places = self.shared.places.lock().unwrap_or_else(|e| e.into_inner());
                let (a, b) = (places.of(site), places.of(far_site));
                drop(places);
                s.calls.insert(port.clone(), call_text(name, frame, port, site, &a.country, far_name, far, far_port, far_site, &b.country));
                changed = true;
            } else {
                s.calls.remove(port.as_str());
            }
        }
        drop(sp);
        if changed {
            self.shared.wake.notify_all();
        }
    }

    /// The caster session restarted: forget the calls; the live ones come back
    /// with the caster's resend.
    pub fn reset_calls(&self, protocol: &str) {
        for s in self.speakers().values_mut().filter(|s| s.protocol == protocol) {
            s.calls.clear();
        }
    }

    /// One frame's speaker, until the frame stops being hosted: its ident,
    /// then its live connections round robin, silent while it has none.
    fn speak_for(self, frame: &str) {
        let mut rng = seed(frame);
        loop {
            let (kind, text, site, protocol) = {
                let mut sp = self.speakers();
                loop {
                    let Some(s) = sp.get_mut(frame) else { return };
                    if let Some(t) = s.ident.take() {
                        break ("ident", t, s.site.clone(), s.protocol.clone());
                    }
                    if !s.calls.is_empty() {
                        s.turn = (s.turn + 1) % s.calls.len();
                        let t = s.calls.values().nth(s.turn).cloned().unwrap_or_default();
                        break ("call", t, s.site.clone(), s.protocol.clone());
                    }
                    sp = self.shared.wake.wait_timeout(sp, Duration::from_secs(2)).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0);
                }
            };
            let country = self.shared.places.lock().unwrap_or_else(|e| e.into_inner()).of(&site).country;
            let accent = wire::accent_of(&country, &site, frame);
            let pcm = self.synth(&accent, &text);
            self.send(&protocol, frame, kind, &text, &pcm, &mut rng);
            thread::sleep(self.settings.gap);
        }
    }

    /// Speech for `text` in `accent`, made once and kept; at most
    /// `synth_parallel` espeak-ng processes at a time.
    fn synth(&self, accent: &str, text: &str) -> Arc<Vec<i16>> {
        let key = (accent.to_string(), text.to_string());
        if let Some(p) = self.shared.said.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            return p.clone();
        }
        {
            let mut free = self.shared.synth_slots.lock().unwrap_or_else(|e| e.into_inner());
            while *free == 0 {
                free = self.shared.synth_free.wait(free).unwrap_or_else(|e| e.into_inner());
            }
            *free -= 1;
        }
        let pcm = Arc::new(if self.espeak { speak(accent, text) } else { tones(text) });
        *self.shared.synth_slots.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        self.shared.synth_free.notify_one();
        let mut said = self.shared.said.lock().unwrap_or_else(|e| e.into_inner());
        if said.len() > 4000 {
            said.clear();
        }
        said.insert(key, pcm.clone());
        pcm
    }

    /// The wave sender: both cuts at once, each chunk sent as its audio has
    /// played out (times `pace`), some damaged or dropped on the way.
    fn send(&self, protocol: &str, frame: &str, kind: &str, text: &str, pcm: &[i16], rng: &mut u64) {
        let id = format!("{kind}-{}", now_ms());
        let t = Instant::now();
        for (due, cut, mut c) in schedule(&id, kind, text, pcm, self.settings.pace) {
            if let Some(w) = due.checked_sub(t.elapsed()) {
                thread::sleep(w);
            }
            let stats = &self.shared.stats;
            match fault(rng, self.settings.faults, &mut c) {
                Fault::Dropped => {
                    stats.dropped.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
                Fault::Damaged => {
                    stats.damaged.fetch_add(1, Ordering::Relaxed);
                }
                Fault::None => {}
            }
            c.sent_ms = t.elapsed().as_millis() as u64;
            let payload = c.encode();
            let topic = wire::topic(protocol, frame, cut);
            if let Some(client) = &self.client
                && !topic.is_empty()
                && apk_plugin_runner::loopback::published(client.try_publish(topic, QoS::AtMostOnce, false, payload.clone()).is_ok())
            {
                stats.chunks.fetch_add(1, Ordering::Relaxed);
                stats.bytes.fetch_add(payload.len() as u64, Ordering::Relaxed);
            }
        }
        self.shared.stats.sayings.fetch_add(1, Ordering::Relaxed);
    }
}

/// Both cuts of one saying, merged by when each chunk is due: a chunk is due
/// once its audio has played (`index × cut + its own length` seconds, times
/// `pace`), exactly frame-sim's per-cut timing, on one thread.
pub fn schedule(id: &str, kind: &str, text: &str, pcm: &[i16], pace: f64) -> Vec<(Duration, usize, Chunk)> {
    let mut out: Vec<(Duration, usize, Chunk)> = wire::CUTS
        .iter()
        .flat_map(|&cut| {
            wire::cut(id, kind, text, pcm, RATE, cut).into_iter().map(move |c| {
                let due = Duration::from_secs_f64((c.index * cut * RATE as usize + c.pcm.len()) as f64 / RATE as f64 * pace);
                (due, cut, c)
            })
        })
        .collect();
    out.sort_by_key(|(due, cut, c)| (*due, *cut, c.index));
    out
}

#[derive(Debug, PartialEq, Eq)]
pub enum Fault {
    None,
    Dropped,
    Damaged,
}

/// frame-sim's damage in transit: below `faults / 2` the chunk is dropped,
/// below `faults` one sample is flipped (its CRC then fails at the caster).
pub fn fault(rng: &mut u64, faults: f64, c: &mut Chunk) -> Fault {
    let roll = next(rng);
    if roll < faults / 2.0 {
        return Fault::Dropped;
    }
    if roll < faults && !c.pcm.is_empty() {
        let i = (next(rng) * c.pcm.len() as f64) as usize % c.pcm.len();
        c.pcm[i] ^= 0x2A5;
        return Fault::Damaged;
    }
    Fault::None
}

/// What a frame says when it is first hosted.
pub fn ident_text(frame: &str, site: &str, country: &str, continent: &str, protocol: &str, host: &str) -> String {
    format!(
        "This is frame {}. {}, {}, {}. Airport {}. {} protocol, simulator {}.",
        say_id(frame),
        site,
        country,
        continent,
        wire::spell(&airport_of(site)),
        say_id(protocol),
        say_id(host)
    )
}

/// What a frame says, over and over, while it carries a connection.
#[allow(clippy::too_many_arguments)]
pub fn call_text(name: &str, frame: &str, port: &str, site: &str, country: &str, far_name: &str, far: &str, far_port: &str, far_site: &str, far_country: &str) -> String {
    format!(
        "Connection from {}, on {} {}, {}, {}, airport {}. To {}, on {} {}, {}, {}, airport {}.",
        name,
        say_id(frame),
        say_port(port),
        site,
        country,
        wire::spell(&airport_of(site)),
        far_name,
        say_id(far),
        say_port(far_port),
        far_site,
        far_country,
        wire::spell(&airport_of(far_site)),
    )
}

/// "dante-01" → "dante 01": said as words and digits, not a minus sign.
pub fn say_id(id: &str) -> String {
    id.replace(['-', '_'], " ")
}

/// "U03" → "user port 3", "C2" → "caster 2".
pub fn say_port(p: &str) -> String {
    match (p.get(..1), p.get(1..).and_then(|n| n.parse::<usize>().ok())) {
        (Some("U"), Some(n)) => format!("user port {n}"),
        (Some("C"), Some(n)) => format!("caster {n}"),
        _ => p.to_string(),
    }
}

pub fn espeak_ok() -> bool {
    Command::new("espeak-ng").arg("--version").output().is_ok_and(|o| o.status.success())
}

/// Speak `text` in `accent` at the voice rate; the plain voice when the
/// accent is not installed; tones when espeak-ng gives nothing.
pub fn speak(accent: &str, text: &str) -> Vec<i16> {
    for v in [accent, "en-us"] {
        if let Ok(o) = Command::new("espeak-ng").args(["-v", v, "-s", "165", "--stdout", text]).output()
            && let Some((pcm, rate)) = wire::wav_decode(&o.stdout).filter(|(p, _)| !p.is_empty())
        {
            return wire::resample(&pcm, rate, RATE);
        }
    }
    tones(text)
}

/// No speech engine: one short tone per character, pitched by the letter.
pub fn tones(text: &str) -> Vec<i16> {
    let step = RATE as usize / 12;
    let mut out = Vec::new();
    for ch in text.chars() {
        let f = if ch.is_alphanumeric() { 300.0 + (ch.to_ascii_lowercase() as u32 % 40) as f64 * 25.0 } else { 0.0 };
        for i in 0..step {
            let env = (i.min(step - i) as f64 / 80.0).min(1.0);
            out.push((f64::sin(std::f64::consts::TAU * f * i as f64 / RATE as f64) * 6000.0 * env) as i16);
        }
    }
    out
}

fn now_ms() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
}

fn seed(frame: &str) -> u64 {
    ((now_ms() as u64) ^ ((wire::crc32(frame.as_bytes()) as u64) << 32)) | 1
}

fn next(x: &mut u64) -> f64 {
    *x ^= *x << 13;
    *x ^= *x >> 7;
    *x ^= *x << 17;
    (*x >> 11) as f64 / (1u64 << 53) as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice_wire::Reassembler;

    fn settings() -> VoiceSettings {
        VoiceSettings { faults: 0.0, pace: 0.0, gap: Duration::from_millis(1), synth_parallel: 2 }
    }

    #[test]
    fn words_for_ids_and_ports() {
        assert_eq!(say_id("dante-01"), "dante 01");
        assert_eq!(say_port("U03"), "user port 3");
        assert_eq!(say_port("C2"), "caster 2");
        assert_eq!(say_port("X9"), "X9");
        assert!(!tones("ab").is_empty());
    }

    #[test]
    fn the_ident_says_where_the_frame_is() {
        let t = ident_text("dante-01", "Copenhagen", "Denmark", "Europe", "dante", "apk-shop");
        assert_eq!(t, "This is frame dante 01. Copenhagen, Denmark, Europe. Airport C P H. dante protocol, simulator apk shop.");
    }

    #[test]
    fn both_cuts_are_merged_by_due_time_and_cover_the_audio() {
        let pcm = tones("hello there, frame"); // 18 chars × 1/12 s = 1.5 s
        let s = schedule("ident-1", "ident", "hi", &pcm, 1.0);
        let ones = s.iter().filter(|(_, c, _)| *c == 1).count();
        let fives = s.iter().filter(|(_, c, _)| *c == 5).count();
        assert_eq!((ones, fives), (2, 1));
        assert!(s.windows(2).all(|w| w[0].0 <= w[1].0), "sorted by due time");
        // The 1 s cut's first chunk is due after one second of audio.
        assert_eq!(s[0].0, Duration::from_secs(1));
        // pace scales every due time.
        assert_eq!(schedule("i", "ident", "hi", &pcm, 2.0)[0].0, Duration::from_secs(2));
    }

    #[test]
    fn the_payload_is_the_contracts_v1_shape_and_the_casters_reassembler_takes_it() {
        let pcm = tones("abcdefghijklmnopqrstuvwxyz"); // a bit over 2 s
        let mut r = Reassembler::new(Duration::from_millis(0));
        for (_, cut, c) in schedule("call-7", "call", "Connection from Anthony", &pcm, 1.0) {
            let p = c.encode();
            let f: Vec<&str> = p.split('|').collect();
            // V1|id|cut|index|total|rate|crc32 (8 hex)|kind|b64 text|b64 pcm|sent_ms
            assert_eq!(f.len(), 11, "{p}");
            assert_eq!((f[0], f[1], f[2], f[5], f[7]), ("V1", "call-7", cut.to_string().as_str(), "8000", "call"));
            assert_eq!(f[6].len(), 8);
            assert!(f[6].chars().all(|ch| ch.is_ascii_hexdigit()));
            assert_eq!(Chunk::decode(&p).map(|d| d.pcm), Some(c.pcm.clone()));
            assert!(r.offer("dante-01", &p));
        }
        let got = r.ready();
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].text.as_str(), got[0].lost, got[0].pcm.len()), ("Connection from Anthony", 0, pcm.len()));
    }

    #[test]
    fn a_damaged_or_dropped_one_second_chunk_is_corrected_from_the_five_second_cut() {
        let pcm = tones("abcdefghijklmnopqrstuvwxyz");
        let mut r = Reassembler::new(Duration::from_millis(0));
        for (_, cut, mut c) in schedule("call-8", "call", "x", &pcm, 1.0) {
            if cut == 1 && c.index == 0 {
                continue; // dropped
            }
            if cut == 1 && c.index == 1 {
                c.pcm[0] ^= 0x2A5; // damaged
            }
            r.offer("dante-01", &c.encode());
        }
        let got = r.ready();
        assert_eq!((got[0].lost, got[0].corrected_from_5s), (0, 2));
        assert_eq!(got[0].pcm, pcm);
    }

    #[test]
    fn faults_drop_and_damage_their_share() {
        let mut rng = 0x9E37_79B9_7F4A_7C15u64;
        let (mut dropped, mut damaged) = (0, 0);
        for _ in 0..10_000 {
            let mut c = wire::cut("i", "ident", "t", &tones("ab"), RATE, 1).remove(0);
            match fault(&mut rng, 0.2, &mut c) {
                Fault::Dropped => dropped += 1,
                Fault::Damaged => {
                    damaged += 1;
                    assert!(!c.intact());
                }
                Fault::None => assert!(c.intact()),
            }
        }
        assert!((800..1200).contains(&dropped), "{dropped}");
        assert!((800..1200).contains(&damaged), "{damaged}");
        let mut c = wire::cut("i", "ident", "t", &tones("ab"), RATE, 1).remove(0);
        assert_eq!(fault(&mut rng, 0.0, &mut c), Fault::None);
    }

    #[test]
    fn an_end_to_end_line_through_a_frame_of_ours_is_said_until_it_opens() {
        let v = Voice::offline(settings(), "apk-shop");
        // A speaker without its thread: insert directly, as `host` would.
        v.speakers().insert("dante-01".into(), Speaker { protocol: "dante".into(), site: "Boston".into(), ..Default::default() });
        let close = Line::parse("Boston,dante-01,U03,Anthony,CLOSE,Ann,U05,sip-02,Auckland").unwrap();
        v.on_line(&close);
        let said = v.speakers()["dante-01"].calls["U03"].clone();
        assert!(said.starts_with("Connection from Anthony, on dante 01 user port 3, Boston"), "{said}");
        assert!(said.contains("To Ann, on sip 02 user port 5, Auckland"), "{said}");
        assert_eq!(v.talking(), (1, 1));
        v.on_line(&close.flipped());
        assert_eq!(v.talking(), (1, 0));
        // A local line or another frame's line says nothing.
        v.on_line(&Line::parse("Boston,dante-01,U01,A,CLOSE,B,C0,dante-01,Boston").unwrap());
        assert_eq!(v.talking(), (1, 0));
    }

    #[test]
    fn hosting_names_speakers_and_drops_only_this_protocols_frames() {
        let v = Voice::offline(settings(), "h");
        v.speakers().insert("sip-01".into(), Speaker { protocol: "sip".into(), ..Default::default() });
        v.speakers().insert("dante-09".into(), Speaker { protocol: "dante".into(), ..Default::default() });
        v.host("dante", &[]);
        let ids: Vec<String> = v.speakers().keys().cloned().collect();
        assert_eq!(ids, ["sip-01"]);
    }
}
