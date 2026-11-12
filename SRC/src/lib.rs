// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! apkaudio-trunk_sim — Trunk-Caster's intercom frame simulators on the plugin
//! SDK (ROAD-3440, step 4). Rewritten from frame-sim (INTERCOM.Caster
//! `SRC/TRUNK-SIMULATOR/frame-sim`, kept there as the reference).
//!
//! ONE CONTAINER, A SIMULATOR PER PROTOCOL. frame-sim was one container per
//! protocol, 28 of them hand-listed in a compose file; the runner gives a
//! container one mailbox, so here one container hosts every protocol, each on
//! its own thread with its own Ward-Beck session ([`worker`]). Which protocols
//! exist is not written anywhere in this crate: it is read off the caster's
//! retained frame documents ([`roster`]), narrowed by config.ini.
//!
//! ```text
//! heard   trunk/Frame/{frame}                         retained   the roster: each frame document's device (protocol, site, ports), contracts 0.8.0
//!         trunk/Device/Frame/{frame}                  retained   the same from a 0.7.0 caster (read for one release)
//!         trunk/incoming/state                         retained   `unavailable` = the caster's will: host nothing
//!         trunk_sim/{protocol}/Frames/line             —          the MQTT twins of Ward-Beck lines, one batch per protocol (contracts 0.7.0)
//!         trunk_sim/{protocol}/Frame/{frame}/line      —          the same per frame, from a 0.6.0 caster (read for one release)
//!         trunk/Site/{slug}                            retained   where a site is, for the voices
//! said    trunk_sim/{protocol}/Frames/state            retained   every hosted frame's SimFrame (contracts/TRUNK.md), ≤ 1/s per protocol
//!         trunk_sim/{protocol}/Frames/ack              —          the applied lines per frame, one batch per protocol: ≤ batch_ms, ≤ batch_max
//!         trunk_sim/{protocol}/Frame/{frame}/reject    —          reason|line
//!         trunk_sim/Device/{protocol}/{field}          —          the protocol as a device (panel, presence)
//!         trunk_sim/{protocol}/Frame/{frame}/voice1|5  —          the frames' voices ([`voice`], own broker session)
//! wire    TCP to the caster's Ward-Beck port (caster), one session per protocol
//! ```

pub mod roster;
pub mod self_test;
pub mod sim;
pub mod validate;
pub mod voice;
pub mod voice_wire;
pub mod places;
pub mod worker;

use roster::{Roster, Wanted, frame_of_topic, legacy_frame_of_topic, parse_frame, parse_frame_doc};
use rumqttc::{Event, Packet, QoS};
use std::collections::BTreeMap;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The bus token: `trunk_sim` (`apkaudio_contracts::trunk::SIM_TOKEN`).
pub const TOKEN: &str = apkaudio_contracts::trunk::SIM_TOKEN;

/// The compiled-in config.ini — a self test and the agent read the same text.
pub const CONFIG_INI: &str = include_str!("../config.ini");

/// Every tunable this agent reads, from `[trunk_sim]` in config.ini.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub protocols: Wanted,
    pub max_frames: usize,
    pub caster: String,
    pub checkin: Duration,
    pub validate: Duration,
    pub double_validate: bool,
    pub restate: Duration,
    pub state_coalesce: Duration,
    /// How long an ack waits to share a message with its frame's next acks (contracts 0.6.0).
    pub batch: Duration,
    /// The most acks one message carries.
    pub batch_max: usize,
    pub voice: bool,
    pub voice_settings: voice::VoiceSettings,
}

/// Keys of `[trunk_sim]` this parser does not own: the runner's.
const RUNNER_KEYS: [&str; 5] = ["raise", "serves", "panels_expire_after_s", "presence_protocols", "presence_inactive_after_s"];

impl Settings {
    /// Parse `[trunk_sim]` out of an ini text. A missing or malformed key is
    /// named, and the error says which, rather than a value guessed.
    pub fn from_ini(text: &str) -> Result<Settings, String> {
        let mut in_section = false;
        let mut kv: BTreeMap<String, String> = BTreeMap::new();
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                in_section = line == format!("[{TOKEN}]");
                continue;
            }
            if !in_section || line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { return Err(format!("not key = value: {line}")) };
            let k = k.trim();
            if RUNNER_KEYS.contains(&k) {
                continue;
            }
            kv.insert(k.to_string(), v.trim().to_string());
        }
        let get = |k: &str| kv.get(k).cloned().ok_or(format!("config.ini declares no {k}"));
        let num = |k: &str| -> Result<u64, String> {
            let v = get(k)?;
            v.parse::<u64>().map_err(|_| format!("{k} = {v} is not a whole number"))
        };
        let flag = |k: &str| -> Result<bool, String> {
            match get(k)?.as_str() {
                "true" | "on" | "yes" => Ok(true),
                "false" | "off" | "no" => Ok(false),
                v => Err(format!("{k} = {v} is not on/off")),
            }
        };
        let frac = |k: &str| -> Result<f64, String> {
            let v = get(k)?;
            let f = v.parse::<f64>().map_err(|_| format!("{k} = {v} is not a number"))?;
            if !(0.0..=0.9).contains(&f) {
                return Err(format!("{k} = {v} is outside 0–0.9"));
            }
            Ok(f)
        };
        let s = Settings {
            protocols: Wanted::parse(&get("protocols")?)?,
            max_frames: num("max_frames")? as usize,
            caster: get("caster")?,
            checkin: Duration::from_secs(num("checkin_s")?),
            validate: Duration::from_millis(num("validate_ms")?),
            double_validate: flag("double_validate")?,
            restate: Duration::from_secs(num("restate_s")?),
            state_coalesce: Duration::from_millis(num("state_coalesce_ms")?),
            batch: Duration::from_millis(num("batch_ms")?),
            batch_max: num("batch_max")? as usize,
            voice: flag("voice")?,
            voice_settings: voice::VoiceSettings {
                faults: frac("voice_faults")?,
                pace: {
                    let v = get("voice_pace")?;
                    let p = v.parse::<f64>().map_err(|_| format!("voice_pace = {v} is not a number"))?;
                    if !(0.0..=10.0).contains(&p) {
                        return Err(format!("voice_pace = {v} is outside 0–10"));
                    }
                    p
                },
                gap: Duration::from_millis(num("voice_gap_ms")?),
                synth_parallel: num("voice_synth_parallel")? as usize,
            },
        };
        if s.batch.is_zero() || !(1..=apkaudio_contracts::trunk::BATCH_MAX).contains(&s.batch_max) {
            return Err(format!("batch_ms must be above 0 and batch_max within 1–{}", apkaudio_contracts::trunk::BATCH_MAX));
        }
        if s.voice_settings.synth_parallel == 0 {
            return Err("voice_synth_parallel must be above 0".into());
        }
        if s.checkin.is_zero() || s.restate.is_zero() || s.validate.is_zero() || s.state_coalesce.is_zero() {
            return Err("checkin_s, restate_s, validate_ms and state_coalesce_ms must be above 0".into());
        }
        if !s.caster.contains(':') {
            return Err(format!("caster = {} is not host:port", s.caster));
        }
        if let Some(k) = kv.keys().find(|k| !KEYS.contains(&k.as_str())) {
            return Err(format!("config.ini declares {k}, which nothing reads"));
        }
        Ok(s)
    }

    /// config.ini with the environment laid over it.
    pub fn load() -> Result<Settings, String> {
        let mut s = Settings::from_ini(CONFIG_INI)?;
        if let Ok(v) = std::env::var("APK_TRUNK_SIM_PROTOCOLS")
            && !v.trim().is_empty()
        {
            s.protocols = Wanted::parse(&v)?;
        }
        if let Ok(v) = std::env::var("APK_TRUNK_SIM_VOICE")
            && !v.trim().is_empty()
        {
            s.voice = match v.trim() {
                "on" | "true" | "yes" => true,
                "off" | "false" | "no" => false,
                other => return Err(format!("APK_TRUNK_SIM_VOICE = {other} is not on/off")),
            };
        }
        if let Ok(v) = std::env::var("APK_TRUNK_CASTER_WB")
            && !v.trim().is_empty()
        {
            s.caster = v.trim().to_string();
        }
        Ok(s)
    }
}

const KEYS: [&str; 15] = [
    "protocols",
    "max_frames",
    "caster",
    "checkin_s",
    "validate_ms",
    "double_validate",
    "restate_s",
    "state_coalesce_ms",
    "batch_ms",
    "batch_max",
    "voice",
    "voice_faults",
    "voice_pace",
    "voice_gap_ms",
    "voice_synth_parallel",
];

/// What this container says about itself on `incoming/detail`.
pub fn detail(settings: &Settings, hosted: &BTreeMap<String, usize>, caster_up: bool, voice: Option<&voice::Voice>) -> String {
    let mut d = if !caster_up {
        "the caster is unavailable (its last will): hosting nothing".to_string()
    } else if hosted.is_empty() {
        "no caster frames heard yet (trunk/Frame/#): hosting nothing".to_string()
    } else {
        let list: Vec<String> = hosted.iter().map(|(p, n)| format!("{p}×{n}")).collect();
        format!("simulating {} protocols, Ward-Beck to {}: {}", hosted.len(), settings.caster, list.join(", "))
    };
    d.push_str(if settings.double_validate { "; lines double validated (TCP + MQTT)" } else { "; TCP lines apply alone" });
    match voice {
        Some(v) => {
            use std::sync::atomic::Ordering::Relaxed;
            let (frames, talking) = v.talking();
            let st = v.stats();
            d.push_str(&format!(
                "; voices on ({}): {talking} of {frames} frames talking, {} sayings, {} chunks / {} kB sent, {} dropped, {} damaged",
                if v.espeak() { "espeak-ng" } else { "espeak-ng missing: tones" },
                st.sayings.load(Relaxed),
                st.chunks.load(Relaxed),
                st.bytes.load(Relaxed) / 1000,
                st.dropped.load(Relaxed),
                st.damaged.load(Relaxed),
            ));
        }
        None => d.push_str("; voices off (voice = off)"),
    }
    d
}

fn lines_of(texts: &[String]) -> Vec<apkaudio_contracts::trunk::Line> {
    texts
        .iter()
        .filter_map(|t| apkaudio_contracts::trunk::Line::parse(t).ok())
        .filter(|l| !l.is_checkin())
        .collect()
}

/// The twins in one 0.6.0 `…/Frame/{frame}/line` payload, in order: a check-in
/// or a line that does not parse is skipped (as a bad TCP line is), the rest
/// each validated on their own.
pub fn twins(payload: &[u8]) -> Result<Vec<apkaudio_contracts::trunk::Line>, String> {
    Ok(lines_of(&apkaudio_contracts::trunk::parse_line_batch(&String::from_utf8_lossy(payload))?))
}

/// The twins in one `…/Frames/line` payload (contracts 0.7.0): every frame's,
/// each frame's in order, with the same skips. Each line names its own frames,
/// so the order across frames does not matter to validation.
pub fn protocol_twins(payload: &[u8]) -> Result<Vec<apkaudio_contracts::trunk::Line>, String> {
    let by = apkaudio_contracts::trunk::parse_protocol_line_batch(&String::from_utf8_lossy(payload))?;
    Ok(by.values().flat_map(|texts| lines_of(texts)).collect())
}

fn host_name() -> String {
    std::env::var("APK_NODE")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok().map(|s| s.trim().to_string()))
        .unwrap_or_else(|| "trunk-sim".into())
}

struct Shared {
    roster: Roster,
    caster_up: bool,
    workers: BTreeMap<String, Sender<worker::Msg>>,
    hosted: BTreeMap<String, usize>,
    voice: Option<voice::Voice>,
}

/// Bring the threads in line with the roster: start a simulator for each new
/// protocol, re-host every one, and end those with nothing left to host.
fn reconcile(shared: &mut Shared, settings: &Settings, client: &rumqttc::Client, host: &str) {
    let hosted = if shared.caster_up { shared.roster.hosted(&settings.protocols, settings.max_frames) } else { BTreeMap::new() };
    let gone: Vec<String> = shared.workers.keys().filter(|p| !hosted.contains_key(*p)).cloned().collect();
    for p in gone {
        if let Some(tx) = shared.workers.remove(&p) {
            let _ = tx.send(worker::Msg::Host(Vec::new()));
        }
    }
    for (p, frames) in &hosted {
        let tx = shared.workers.entry(p.clone()).or_insert_with(|| {
            let (tx, rx) = channel();
            let (p, client, settings, host, voice) = (p.clone(), client.clone(), settings.clone(), host.to_string(), shared.voice.clone());
            std::thread::spawn(move || worker::run(p, rx, client, settings, host, voice));
            tx
        });
        let _ = tx.send(worker::Msg::Host(frames.clone()));
    }
    shared.hosted = hosted.iter().map(|(p, f)| (p.clone(), f.len())).collect();
}

/// The agent: blocking, run on its own thread by the runner.
pub fn run_trunk_sim_agent(mqtt_host: &str, mqtt_port: u16) {
    let settings = match Settings::load() {
        Ok(s) => s,
        Err(why) => {
            apk_plugin_runner::elog!(error, "🛑 [{TOKEN}] {why}");
            apk_plugin_runner::loopback::fatal(format!("config.ini: {why}"));
            return;
        }
    };
    let host = host_name();
    let (client, mut connection) = apk_plugin_runner::session::Session::new(TOKEN, "agent")
        .to(mqtt_host, mqtt_port)
        .keep_alive(Duration::from_secs(30))
        .capacity(1024)
        // A protocol's batch (≤ 500 lines) and its whole state document run past
        // rumqttc's 10 KiB ceiling, which would kill the session (ROAD-3467).
        .max_packet(1 << 20)
        .connect();

    let frame_filter = roster::frame_filter();
    let legacy_frame_filter = roster::legacy_frame_filter();
    let sim_root = apkaudio_contracts::topics::protocols(TOKEN, &[]).unwrap_or_default();
    // The protocol batches (0.7.0) and, for one release, a 0.6.0 caster's per-frame ones.
    let line_filter = format!("{sim_root}/+/{}/line", apkaudio_contracts::trunk::PROTOCOL_LEVEL);
    let legacy_line_filter = format!("{sim_root}/+/Frame/+/line");
    let caster_state = apkaudio_contracts::baremetal_io::module_incoming(apkaudio_contracts::trunk::TOKEN, "state")
        .map(|(t, _)| t)
        .unwrap_or_default();

    // The voices: their own broker session, so a chunk never queues behind a line.
    let voice = settings.voice.then(|| voice::Voice::start(settings.voice_settings.clone(), mqtt_host, mqtt_port, &host));
    // `trunk/Site/+`. The builder refuses a wildcard segment, so the filter is
    // the built prefix plus `+` (an empty filter is a malformed SUBSCRIBE).
    let site_prefix = format!("{}/", apkaudio_contracts::topics::protocols(apkaudio_contracts::trunk::TOKEN, &["Site"]).unwrap_or_default());
    let site_filter = format!("{site_prefix}+");
    let shared = Arc::new(Mutex::new(Shared {
        roster: Roster::default(),
        caster_up: true,
        workers: BTreeMap::new(),
        hosted: BTreeMap::new(),
        voice: voice.clone(),
    }));
    {
        let (shared, client, settings, host) = (shared.clone(), client.clone(), settings.clone(), host.clone());
        let (frame_filter, line_filter, legacy_line_filter, caster_state) = (frame_filter.clone(), line_filter.clone(), legacy_line_filter.clone(), caster_state.clone());
        let (site_filter, site_prefix, voice) = (site_filter.clone(), site_prefix.clone(), voice.clone());
        let legacy_frame_filter = legacy_frame_filter.clone();
        std::thread::spawn(move || {
            let mut backoff = apkaudio_contracts::broker_backoff::Backoff::new();
            for event in connection.iter() {
                let Some(event) = apkaudio_contracts::broker_backoff::step(TOKEN, &mut backoff, event, |e| {
                    matches!(e, rumqttc::ConnectionError::ConnectionRefused(_))
                }) else {
                    continue;
                };
                match event {
                    Event::Incoming(Packet::ConnAck(_)) => {
                        let wanted = [&frame_filter, &legacy_frame_filter, &line_filter, &legacy_line_filter, &caster_state, &site_filter];
                        for f in wanted.into_iter().take(if voice.is_some() { 6 } else { 5 }) {
                            let _ = client.try_subscribe(f.clone(), QoS::AtLeastOnce);
                        }
                    }
                    Event::Incoming(Packet::Publish(p)) => {
                        if let (Some(v), Some(slug)) = (&voice, p.topic.strip_prefix(site_prefix.as_str())) {
                            v.set_site(slug, &p.payload);
                        } else if let Some(id) = frame_of_topic(&p.topic) {
                            let info = parse_frame_doc(&id, &p.payload);
                            let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
                            if s.roster.set(&id, info) {
                                reconcile(&mut s, &settings, &client, &host);
                            }
                        } else if let Some(id) = legacy_frame_of_topic(&p.topic) {
                            let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
                            if s.roster.set_legacy(&id, parse_frame(&p.payload)) {
                                reconcile(&mut s, &settings, &client, &host);
                            }
                        } else if p.topic == caster_state {
                            let up = String::from_utf8_lossy(&p.payload).trim() != "unavailable";
                            let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
                            if s.caster_up != up {
                                s.caster_up = up;
                                reconcile(&mut s, &settings, &client, &host);
                            }
                        } else if let Some((protocol, from, lines)) = match apkaudio_contracts::trunk::parse_sim_protocol_topic(&p.topic) {
                            // A protocol's batch of twins (contracts 0.7.0): every frame's, in order.
                            Some((protocol, leaf)) if leaf == "line" => Some((protocol, "Frames".to_string(), protocol_twins(&p.payload))),
                            Some(_) => None,
                            // A 0.6.0 caster's per-frame batch, read for one release.
                            None => apkaudio_contracts::trunk::parse_sim_topic(&p.topic)
                                .filter(|(_, _, leaf)| leaf == "line")
                                .map(|(protocol, frame, _)| (protocol, frame, twins(&p.payload))),
                        } {
                            // TRAFFIC, counted for the loopback telemetry
                            // (ROAD-3478): the bus is the trunk's wire, and this
                            // is one batch of the caster's lines, refused or not.
                            apk_plugin_runner::loopback::packet_received();
                            let lines = match lines {
                                Ok(lines) => lines,
                                Err(why) => {
                                    apk_plugin_runner::elog!(warn, "⚠️  [{TOKEN}] {protocol}/{from}: line batch refused ({why})");
                                    continue;
                                }
                            };
                            let s = shared.lock().unwrap_or_else(|e| e.into_inner());
                            if let (Some(tx), false) = (s.workers.get(&protocol), lines.is_empty()) {
                                let _ = tx.send(worker::Msg::Mqtt(lines));
                            }
                        }
                    }
                    _ => {}
                }
            }
        });
    }

    println!("🎛️  [{TOKEN}] frames from {frame_filter}; Ward-Beck to {}; broker {mqtt_host}:{mqtt_port}", settings.caster);
    let mut said = String::new();
    loop {
        apk_plugin_runner::tick();
        let (hosted, up) = {
            let s = shared.lock().unwrap_or_else(|e| e.into_inner());
            (s.hosted.clone(), s.caster_up)
        };
        let d = detail(&settings, &hosted, up, voice.as_ref());
        if d != said || hosted.is_empty() {
            let report = if hosted.is_empty() {
                apkaudio_contracts::agent_state::AgentReport::partial(TOKEN, &d)
            } else {
                apkaudio_contracts::agent_state::AgentReport::listening(TOKEN, &d)
            };
            if let Ok(entries) = report.and_then(|r| r.publications()) {
                for (topic, payload, retain) in entries {
                    apk_plugin_runner::loopback::published(client.try_publish(topic, QoS::AtLeastOnce, retain, payload).is_ok());
                }
                said = d;
            }
        }
        std::thread::sleep(settings.restate);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The manifest the binary compiles in parses, declares the loopback port
    /// and lists every key of config.ini's [trunk_sim] as read (ROAD-3478).
    #[test]
    fn the_compiled_in_manifest_parses_and_reads_every_config_key() {
        let manifest = apkaudio_contracts::embedded_manifest!().expect("agent.toml parses");
        assert_eq!(manifest.name, "trunk_sim");
        assert_eq!(manifest.telemetry_port, 8221);
        let config = apk_plugin_runner::ini_to_json(include_str!("../config.ini"));
        let keys: Vec<&str> = config["trunk_sim"].as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(manifest.unread_config_keys(keys), Some(0), "a [trunk_sim] key nothing reads");
    }

    #[test]
    fn the_compiled_in_config_parses() {
        let s = Settings::from_ini(CONFIG_INI).unwrap();
        assert_eq!(s.protocols, Wanted::All);
        assert_eq!(s.caster, "127.0.0.1:7879");
        assert_eq!(s.validate, Duration::from_millis(3000));
        assert_eq!(s.state_coalesce, Duration::from_millis(1000));
        assert_eq!((s.batch, s.batch_max), (Duration::from_millis(100), 200));
        assert!(s.double_validate);
        assert_eq!(s.voice_settings.gap, Duration::from_millis(600));
        assert!((s.voice_settings.faults - 0.05).abs() < 1e-9);
    }

    #[test]
    fn a_missing_wrong_or_unread_tunable_is_named() {
        let base = CONFIG_INI.replace("checkin_s = 20", "checkin_s = soon");
        assert!(Settings::from_ini(&base).unwrap_err().contains("checkin_s"));
        let base = CONFIG_INI.replace("caster = 127.0.0.1:7879", "caster = nowhere");
        assert!(Settings::from_ini(&base).unwrap_err().contains("caster"));
        let base = CONFIG_INI.replace("voice_gap_ms = 600", "voice_gap_ms = 600\nmystery = 1");
        assert!(Settings::from_ini(&base).unwrap_err().contains("mystery"));
        let base = CONFIG_INI.replace("voice_faults = 0.05", "voice_faults = 2");
        assert!(Settings::from_ini(&base).unwrap_err().contains("voice_faults"));
        let base = CONFIG_INI.replace("voice_synth_parallel = 4", "voice_synth_parallel = 0");
        assert!(Settings::from_ini(&base).unwrap_err().contains("voice_synth_parallel"));
        let base = CONFIG_INI.replace("batch_max = 200", "batch_max = 501");
        assert!(Settings::from_ini(&base).unwrap_err().contains("batch_max"));
        let base = CONFIG_INI.replace("restate_s = 10\n", "");
        assert!(Settings::from_ini(&base).unwrap_err().contains("restate_s"));
    }

    #[test]
    fn the_runner_keys_are_left_to_the_runner() {
        assert!(CONFIG_INI.contains("raise = compose") && CONFIG_INI.contains("serves = trunk_sim"));
        assert!(Settings::from_ini(CONFIG_INI).is_ok());
    }

    #[test]
    fn detail_says_what_is_hosted_and_what_is_refused() {
        let mut s = Settings::from_ini(CONFIG_INI).unwrap();
        let hosted: BTreeMap<String, usize> = [("dante".to_string(), 10), ("sip".to_string(), 10)].into();
        assert!(detail(&s, &hosted, true, None).contains("simulating 2 protocols"));
        assert!(detail(&s, &BTreeMap::new(), false, None).contains("unavailable"));
        assert!(detail(&s, &hosted, true, None).contains("voices off"));
        s.voice = true;
        let v = voice::Voice::offline(s.voice_settings.clone(), "h");
        assert!(detail(&s, &hosted, true, Some(&v)).contains("voices on"));
    }
}

#[cfg(test)]
mod filter_tests {
    /// The subscription filters the agent builds are never empty (an empty
    /// SUBSCRIBE is a malformed packet: the broker drops the whole session).
    #[test]
    fn the_site_filter_is_a_real_wildcard() {
        let prefix = format!("{}/", apkaudio_contracts::topics::protocols(apkaudio_contracts::trunk::TOKEN, &["Site"]).unwrap());
        assert_eq!(format!("{prefix}+"), "APK.audio/System/Protocols/trunk/Site/+");
        assert!(apkaudio_contracts::topics::protocols(apkaudio_contracts::trunk::TOKEN, &["Site", "+"]).is_err(), "the builder still refuses `+`");
    }
}
