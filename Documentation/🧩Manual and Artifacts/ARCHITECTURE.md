# Architecture of PLUGIN.TRUNK_SIM

← [Manual and Artifacts](INDEX.md) · [Repo README](../../README.md)

| Part | File | What |
|---|---|---|
| Entry point | `SRC/src/bin/apk-trunk_sim.rs` | `apk_plugin_runner::main!` — the runner owns the session, last will, `config`, `incoming/api`, self test and health file. |
| Agent | `SRC/src/lib.rs` `run_trunk_sim_agent` | Blocking, on its own thread. Publishes the agent state (`apkaudio_contracts::agent_state`) and ticks the runner's stall clock. |
| Settings | `SRC/config.ini` `[trunk_sim]`, `Settings::from_ini` | Compiled in; published retained by the runner to `<topic>/config`. |
| Self test | `SRC/src/self_test.rs` | `self_test(Depth)` and the JSON door `self_test_json` the runner calls. |
| Container | `Docker/docker-compose.yml` | `extends: plugin-host` (`DISCOVERY.Engine/Docker/plugin-base.yml`), profile `intercom`. |

## Bus

Token `trunk_sim`: `APK.audio/System/Protocols/trunk_sim/…`. Describe each topic this plugin
publishes or reads here once it does real work.
