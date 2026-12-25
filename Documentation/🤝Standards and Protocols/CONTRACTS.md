# PLUGIN.TRUNK_SIM contracts

← [Standards and Protocols](INDEX.md) · [Wiki home](../README.md) · [Repo README](../../README.md)

Every contract that this code keeps. The paths are under `SRC/`. The shapes are in the `trunk` contract (`TRUNK.md`, repository `APK.contracts`).

## MQTT topics (under `APK.audio/System/Protocols/`)

| Topic | Direction | Retained | Content |
|---|---|---|---|
| `trunk/Frame/{frame}` | subscribe | yes | the roster: protocol, site, ports |
| `trunk/Device/Frame/{frame}` | subscribe | yes | the same from a 0.7.0 caster |
| `trunk/incoming/state`, `trunk/Site/{slug}` | subscribe | yes | caster state, site places |
| `trunk_sim/{p}/Frames/line`, `…/Frame/{f}/line` | subscribe | no | the MQTT twin of a line |
| `trunk_sim/{p}/Frames/state` | publish | yes | each hosted frame, at most once a second |
| `trunk_sim/{p}/Frames/ack` | publish | no | applied lines, in batches |
| `trunk_sim/{p}/Frame/{f}/reject` | publish | no | `reason\|line` |
| `trunk_sim/Device/{p}/{field}` | publish | no | the protocol as a device |
| `trunk_sim/{p}/Frame/{f}/voice1`, `voice5` | publish | no | voice chunks |

Kept by `SRC/src/lib.rs:15`, `SRC/src/validate.rs:28`, `SRC/src/sim.rs:147`.

A voice chunk is `V1\|id\|cut\|index\|total\|8000\|crc32\|kind\|text b64\|pcm b64\|sent_ms` (`src/voice_wire.rs`, a copy of the caster's form).

## Network

One TCP session for each protocol to the Ward-Beck port of the caster (`caster`, default `127.0.0.1:7879`).

## Configuration (`config.ini`, `[trunk_sim]`)

`protocols` `*`, `max_frames` 0, `caster`, `checkin_s` 20, `validate_ms` 3000, `double_validate` true, `restate_s` 10, `state_coalesce_ms` 1000, `batch_ms` 100, `batch_max` 200, `voice` off, `voice_faults` 0.05, `voice_pace` 1.0, `voice_gap_ms` 600, `voice_synth_parallel` 4, `panels_expire_after_s` 30, `presence_inactive_after_s` 60. Each is read by `Settings::from_ini`, except the runner keys.

## Environment

`APK_TRUNK_SIM_PROTOCOLS`, `APK_TRUNK_SIM_VOICE`, `APK_TRUNK_CASTER_WB` (`SRC/src/lib.rs:161`), `APK_NODE` (`SRC/src/lib.rs:257`).

## Shared runner contracts

The binary is built on `apk-plugin-runner` (the `APK.plugin.SDK` repository). The runner keeps these contracts for this module. The file paths are those of the monorepo engine tree.

| Contract | Value | Kept by |
|---|---|---|
| Broker | `MQTT_HOST`, `MQTT_PORT`, `APK_MQTT_USERNAME`, `APK_MQTT_PASSWORD` | `DISCOVERY.Engine/SRC/RUNNER/src/lib.rs:338`, `DISCOVERY.Engine/SRC/RUNNER/src/session.rs:27` |
| Config, retained | `APK.audio/System/Protocols/trunk_sim/config` (`config.ini` as JSON), `/status` = `online`, `/host` on a broker that the bench owns | `DISCOVERY.Engine/SRC/RUNNER/src/wire.rs:181` |
| Last will, retained | `APK.audio/System/Protocols/trunk_sim/incoming/state` = `unavailable` | `DISCOVERY.Engine/SRC/RUNNER/src/wire.rs:36` |
| Tick | `APK.audio/System/Protocols/trunk_sim/incoming/telemetry` with `uptime_s`, `pid`, `last_tick_age_s` | `DISCOVERY.Engine/SRC/RUNNER/src/wire.rs:68` |
| API description, retained | `APK.audio/System/Protocols/trunk_sim/incoming/api`; `APK.audio/System/Protocols/trunk_sim/outgoing/api_get` asks for it again | `DISCOVERY.Engine/SRC/RUNNER/src/api.rs:5` |
| Self test | `APK.audio/System/Protocols/trunk_sim/outgoing/selftest` and `/outgoing/selftest_run`; the result comes back in `incoming/` | `DISCOVERY.Engine/SRC/RUNNER/src/wire.rs:337` |
| Config override | `APK_PLUGIN_CONFIG` = a `config.ini` file that replaces the compiled-in one | `DISCOVERY.Engine/SRC/RUNNER/src/group.rs:34` |
| Watchdog and stop | `APK_PLUGIN_STALL_SECS` (default 120), `APK_PLUGIN_DRAIN_SECS` (default 8), `APK_POD` | `DISCOVERY.Engine/SRC/RUNNER/src/lib.rs:370` |
| Command line | no argument runs the agent; `--help` and `--version` print and exit | `DISCOVERY.Engine/SRC/RUNNER/src/lib.rs:365` |
| Disable | `enabled = false`: the process idles and reports "disabled in config" | `DISCOVERY.Engine/SRC/RUNNER/src/lib.rs:434` |
| Loopback telemetry | `GET /status` and `GET /telemetry` on `127.0.0.1:8221`; `APK_TELEMETRY_PORT` moves it, `0` turns it off | `agent.toml` `[telemetry]`, `DISCOVERY.Engine/SRC/RUNNER/src/loopback.rs:53` |
| Presence, retained | `APK.audio/Discovery/…/{deviceId}`: the status of each device | `DISCOVERY.Engine/SRC/RUNNER/src/presence/mod.rs:3` |
| Device panels, retained | `APK.audio/System/Gui/Panels/<key>`, built from `gui/manifest.json` and its template | `DISCOVERY.Engine/SRC/RUNNER/src/panels.rs:92` |

*Part of APK.audio. MIT Licence.*
