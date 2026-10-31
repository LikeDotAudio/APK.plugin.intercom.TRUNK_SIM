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
//! heard   trunk/Device/Frame/{frame}                  retained   the roster (protocol, site, ports)
//!         trunk/incoming/state                         retained   `unavailable` = the caster's will: host nothing
//!         trunk_sim/{protocol}/Frame/{frame}/line      —          the MQTT twin of a Ward-Beck line
//! said    trunk_sim/{protocol}/Frame/{frame}/state     retained   SimFrame (contracts/TRUNK.md)
//!         trunk_sim/{protocol}/Frame/{frame}/ack       —          the applied line
//!         trunk_sim/{protocol}/Frame/{frame}/reject    —          reason|line
//!         trunk_sim/Device/{protocol}/{field}          —          the protocol as a device (panel, presence)
//! wire    TCP to the caster's Ward-Beck port (caster), one session per protocol
//! ```

pub mod roster;
pub mod self_test;
pub mod sim;
pub mod validate;
pub mod worker;

use roster::{Roster, Wanted, frame_of_topic, parse_frame};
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
    pub voice: bool,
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
        let s = Settings {
            protocols: Wanted::parse(&get("protocols")?)?,
            max_frames: num("max_frames")? as usize,
            caster: get("caster")?,
            checkin: Duration::from_secs(num("checkin_s")?),
            validate: Duration::from_millis(num("validate_ms")?),
            double_validate: flag("double_validate")?,
            restate: Duration::from_secs(num("restate_s")?),
            voice: flag("voice")?,
        };
        if s.checkin.is_zero() || s.restate.is_zero() || s.validate.is_zero() {
            return Err("checkin_s, restate_s and validate_ms must be above 0".into());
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
        if let Ok(v) = std::env::var("APK_TRUNK_CASTER_WB")
            && !v.trim().is_empty()
        {
            s.caster = v.trim().to_string();
        }
        Ok(s)
    }
}

const KEYS: [&str; 8] = ["protocols", "max_frames", "caster", "checkin_s", "validate_ms", "double_validate", "restate_s", "voice"];

/// What this container says about itself on `incoming/detail`.
pub fn detail(settings: &Settings, hosted: &BTreeMap<String, usize>, caster_up: bool) -> String {
    let mut d = if !caster_up {
        "the caster is unavailable (its last will): hosting nothing".to_string()
    } else if hosted.is_empty() {
        "no caster frames heard yet (trunk/Device/Frame/#): hosting nothing".to_string()
    } else {
        let list: Vec<String> = hosted.iter().map(|(p, n)| format!("{p}×{n}")).collect();
        format!("simulating {} protocols, Ward-Beck to {}: {}", hosted.len(), settings.caster, list.join(", "))
    };
    d.push_str(if settings.double_validate { "; lines double validated (TCP + MQTT)" } else { "; TCP lines apply alone" });
    if settings.voice {
        d.push_str("; voice = on refused: the frames' voices (espeak-ng) are not ported yet");
    }
    d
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
            let (p, client, settings, host) = (p.clone(), client.clone(), settings.clone(), host.to_string());
            std::thread::spawn(move || worker::run(p, rx, client, settings, host));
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
            eprintln!("🛑 [{TOKEN}] {why}");
            return;
        }
    };
    let host = host_name();
    let (client, mut connection) = apk_plugin_runner::session::Session::new(TOKEN, "agent")
        .to(mqtt_host, mqtt_port)
        .keep_alive(Duration::from_secs(30))
        .capacity(1024)
        .connect();

    let frame_filter = apkaudio_contracts::trunk::frame_topic("+").map(|(t, _)| t).unwrap_or_default();
    let line_filter = format!("{}/+/Frame/+/line", apkaudio_contracts::topics::protocols(TOKEN, &[]).unwrap_or_default());
    let caster_state = apkaudio_contracts::baremetal_io::module_incoming(apkaudio_contracts::trunk::TOKEN, "state")
        .map(|(t, _)| t)
        .unwrap_or_default();

    let shared = Arc::new(Mutex::new(Shared { roster: Roster::default(), caster_up: true, workers: BTreeMap::new(), hosted: BTreeMap::new() }));
    {
        let (shared, client, settings, host) = (shared.clone(), client.clone(), settings.clone(), host.clone());
        let (frame_filter, line_filter, caster_state) = (frame_filter.clone(), line_filter.clone(), caster_state.clone());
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
                        for f in [&frame_filter, &line_filter, &caster_state] {
                            let _ = client.try_subscribe(f.clone(), QoS::AtLeastOnce);
                        }
                    }
                    Event::Incoming(Packet::Publish(p)) => {
                        if let Some(id) = frame_of_topic(&p.topic) {
                            let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
                            s.roster.set(&id, parse_frame(&p.payload));
                            reconcile(&mut s, &settings, &client, &host);
                        } else if p.topic == caster_state {
                            let up = String::from_utf8_lossy(&p.payload).trim() != "unavailable";
                            let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
                            if s.caster_up != up {
                                s.caster_up = up;
                                reconcile(&mut s, &settings, &client, &host);
                            }
                        } else if let Some((protocol, _frame, leaf)) = apkaudio_contracts::trunk::parse_sim_topic(&p.topic)
                            && leaf == "line"
                            && let Ok(line) = apkaudio_contracts::trunk::Line::parse(String::from_utf8_lossy(&p.payload).trim())
                            && !line.is_checkin()
                        {
                            let s = shared.lock().unwrap_or_else(|e| e.into_inner());
                            if let Some(tx) = s.workers.get(&protocol) {
                                let _ = tx.send(worker::Msg::Mqtt(line));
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
        let d = detail(&settings, &hosted, up);
        if d != said || hosted.is_empty() {
            let report = if hosted.is_empty() {
                apkaudio_contracts::agent_state::AgentReport::partial(TOKEN, &d)
            } else {
                apkaudio_contracts::agent_state::AgentReport::listening(TOKEN, &d)
            };
            if let Ok(entries) = report.and_then(|r| r.publications()) {
                for (topic, payload, retain) in entries {
                    let _ = client.try_publish(topic, QoS::AtLeastOnce, retain, payload);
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

    #[test]
    fn the_compiled_in_config_parses() {
        let s = Settings::from_ini(CONFIG_INI).unwrap();
        assert_eq!(s.protocols, Wanted::All);
        assert_eq!(s.caster, "127.0.0.1:7879");
        assert_eq!(s.validate, Duration::from_millis(3000));
        assert!(s.double_validate && !s.voice);
    }

    #[test]
    fn a_missing_wrong_or_unread_tunable_is_named() {
        let base = CONFIG_INI.replace("checkin_s = 20", "checkin_s = soon");
        assert!(Settings::from_ini(&base).unwrap_err().contains("checkin_s"));
        let base = CONFIG_INI.replace("caster = 127.0.0.1:7879", "caster = nowhere");
        assert!(Settings::from_ini(&base).unwrap_err().contains("caster"));
        let base = CONFIG_INI.replace("voice = off", "voice = off\nmystery = 1");
        assert!(Settings::from_ini(&base).unwrap_err().contains("mystery"));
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
        assert!(detail(&s, &hosted, true).contains("simulating 2 protocols"));
        assert!(detail(&s, &BTreeMap::new(), false).contains("unavailable"));
        s.voice = true;
        assert!(detail(&s, &hosted, true).contains("not ported"));
    }
}
