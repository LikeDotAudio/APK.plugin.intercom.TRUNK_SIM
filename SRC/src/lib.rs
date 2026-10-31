// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! apkaudio-trunk_sim — made from PODS/POD.THICK/PLUGINS/_template.
//!
//! GENERATION B FROM THE FIRST LINE (DISCOVERY.Engine/SRC/Cargo.toml lists the
//! six signals): the house types from `apkaudio-contracts`, `rumqttc` for the
//! bus, `src/<noun>.rs` modules, a lean `config.ini`, a self test, edition 2024.
//!
//! What it does today is the least an agent does: say it is listening, and
//! keep saying so. Replace `run_trunk_sim_agent`'s loop with the real work;
//! keep the `tick()` in it, which is what arms the runner's stall detection.

use std::time::Duration;

pub mod self_test;

/// The compiled-in config.ini — a self test and the agent read the same text.
pub const CONFIG_INI: &str = include_str!("../config.ini");

/// Every tunable this agent reads, from `[trunk_sim]` in config.ini.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub restate: Duration,
}

impl Settings {
    /// Parse `[trunk_sim]` out of an ini text. A missing or malformed key is
    /// named, and the error says which, rather than a value guessed.
    pub fn from_ini(text: &str) -> Result<Settings, String> {
        let mut in_section = false;
        let mut restate_s = None;
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                in_section = line == format!("[{}]", self_test::MODULE);
                continue;
            }
            if !in_section || line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            if let Some((key, value)) = line.split_once('=')
                && key.trim() == "restate_s"
            {
                let value = value.trim();
                restate_s = Some(value.parse::<u64>().map_err(|_| format!("restate_s = {value} is not whole seconds"))?);
            }
        }
        let restate_s = restate_s.ok_or("config.ini declares no restate_s")?;
        if restate_s == 0 {
            return Err("restate_s = 0 would restate in a busy loop".into());
        }
        Ok(Settings { restate: Duration::from_secs(restate_s) })
    }
}

/// The agent: blocking, run on its own thread by the runner.
pub fn run_trunk_sim_agent(mqtt_host: &str, mqtt_port: u16) {
    let settings = match Settings::from_ini(CONFIG_INI) {
        Ok(s) => s,
        Err(why) => {
            // The compiled-in file is wrong: a build defect, said once, loudly.
            eprintln!("🛑 [TRUNK_SIM] {why}");
            return;
        }
    };
    let client_id = format!("apkaudio-trunk_sim-{}", std::process::id());
    let mut options = rumqttc::MqttOptions::new(client_id, mqtt_host, mqtt_port);
    options.set_keep_alive(Duration::from_secs(30));
    if let Some((username, password)) = apkaudio_contracts::broker_auth::credentials() {
        options.set_credentials(username, password);
    }
    let (client, mut connection) = rumqttc::Client::new(options, 64);
    std::thread::spawn(move || {
        apkaudio_contracts::broker_backoff::drain(
            self_test::MODULE,
            connection.iter(),
            |e| matches!(e, rumqttc::ConnectionError::ConnectionRefused(_)),
            |_| {},
        );
    });

    let detail = "template agent: nothing to do yet";
    let state = apkaudio_contracts::agent_state::AgentReport::listening(self_test::MODULE, detail)
        .and_then(|report| report.publications());
    let state = match state {
        Ok(entries) => entries,
        Err(e) => {
            eprintln!("⚠️  [TRUNK_SIM] agent state not publishable: {e:?}");
            Vec::new()
        }
    };
    loop {
        for (topic, payload, retain) in &state {
            let _ = client.publish(topic.clone(), rumqttc::QoS::AtMostOnce, *retain, payload.clone());
        }
        apk_plugin_runner::tick();
        std::thread::sleep(settings.restate);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_compiled_in_config_parses() {
        assert_eq!(Settings::from_ini(CONFIG_INI).map(|s| s.restate), Ok(Duration::from_secs(30)));
    }

    #[test]
    fn a_missing_or_wrong_tunable_is_named_not_guessed() {
        assert!(Settings::from_ini("[trunk_sim]\n").unwrap_err().contains("restate_s"));
        assert!(Settings::from_ini("[trunk_sim]\nrestate_s = soon\n").unwrap_err().contains("restate_s"));
        assert!(Settings::from_ini("[trunk_sim]\nrestate_s = 0\n").is_err());
    }
}
