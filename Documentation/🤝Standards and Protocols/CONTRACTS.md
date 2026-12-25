# PLUGIN.TRUNK_SIM contracts

← [Standards and Protocols](INDEX.md) · [Wiki home](../README.md) · [Repo README](../../README.md)

Every contract that this code keeps. The paths are under `SRC/`. The shapes are in the `trunk` contract (`TRUNK.md`, repository `APK.contracts`).

## MQTT topics (under `APK.audio/System/Protocols/`)

| Topic | Direction | Retained | Content |
|---|---|---|---|
| `trunk/Frame/{frame}` | subscribe | yes | the roster: protocol, site, ports |
| `trunk/Device/Frame/{frame}` | subscribe | yes | the same from a 0.7.0 caster |
| `trunk/incoming/state` | subscribe | yes | `unavailable` stops all simulators |
| `trunk/Site/{slug}` | subscribe (only when voice is on) | yes | `{name, country, continent}` for the spoken place |
| `trunk_sim/{p}/Frames/line`, `…/Frame/{f}/line` | subscribe | no | the MQTT twin of a line |
| `trunk_sim/{p}/Frames/state` | publish | yes | each hosted frame, at most once a second |
| `trunk_sim/{p}/Frames/ack` | publish | no | applied lines, in batches |
| `trunk_sim/{p}/Frame/{f}/reject` | publish | no | `reason\|line` |
| `trunk_sim/Device/{p}/{field}` | publish | no | the protocol as a device |
| `trunk_sim/{p}/Frame/{f}/voice1`, `voice5` | publish | no | voice chunks |

Kept by `SRC/src/lib.rs:314` (subscriptions, QoS 1), `SRC/src/worker.rs:267` (publications), `SRC/src/validate.rs:26`, `SRC/src/sim.rs:171` (reject reasons `only via ward-beck`, `only via mqtt`, `no such port`).

When a protocol has no frames its retained `Frames/state` is erased with an empty payload; old per-frame `trunk_sim/{p}/Frame/{f}/state` topics are erased once (`SRC/src/worker.rs:232`, `:406`).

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

## Payloads

| Item | Contract | Kept by |
|---|---|---|
| `Frames/state` | per frame: `wire_version`, `protocol`, `frame`, `site`, `closed[{input, output}]`, `checked_in_at`, `applied`, `rejects` | `SRC/src/sim.rs:190` |
| `Device/{p}/{field}` | `name`, `model` (`frame-sim`), `protocol`, `status` (`connected`, `connecting`), `caster`, `frames`, `frame_ids`, `closed`, `applied`, `validated`, `rejects`, `waiting`, `checked_in_at`, `last_online`; every `restate_s`, QoS 0 | `SRC/src/sim.rs:206`, `SRC/src/worker.rs:304` |
| Retained frame document | `{frame, device: {id, protocol, site, user_ports, casters}}`; the 0.7.0 form is the `device` object alone | `SRC/src/roster.rs:61`, `:82` |
| Ports | `U<n>` (user) and `C<n>` (caster), inside the frame's counts | `SRC/src/sim.rs:232`, `SRC/src/voice.rs:401` |

## Ward-Beck session (TCP)

Lines of contract `Line`, one per text line, for example `HQ,dante-01,U00,a,CLOSE,b,U05,dante-01,HQ` (`SRC/src/self_test.rs:134`). On connect the simulator announces `{protocol}-*` and then checks in each frame (a check-in line plus one `CLOSE` line per closed crosspoint), again every `checkin_s`. The time field is `<epoch seconds> @<host>`. An applied TCP line is written back. Connect timeout 3 s, retry 1 to 30 s (`SRC/src/worker.rs:106`, `:127`, `:329`, `:359`).

## Voice

A separate MQTT client `apkaudio-trunk_sim-voice-<pid>` publishes chunks with QoS 0 (`SRC/src/voice.rs:101`). Sound is 8000 Hz signed 16-bit little-endian mono; `total` is the sample count of the whole saying; the CRC-32 covers the chunk's PCM bytes; cuts are 1 s and 5 s (`SRC/src/voice_wire.rs:34`, `:331`). Speech comes from `espeak-ng -v <accent> -s 165 --stdout`, with tones when it is missing (`SRC/src/voice.rs:409`).

## Configuration rules

`batch_max` 1 to 500, `voice_faults` 0 to 0.9, `voice_pace` 0 to 10, `caster` = `host:port`; an unknown key stops the program. `raise`, `serves`, `presence_protocols` = `trunk_sim` are read by the runner (`SRC/src/lib.rs:71`, `:140`). `APK_TRUNK_SIM_VOICE` takes `on`, `true`, `yes`, `off`, `false`, `no`.

## Panel manifest

`gui/manifest.json`: family `trunk_sim`, tab `9_TRUNK_SIM`, tree `7_Device_Consoles`, part `protocol/trunk-sim`.

## Exported API

Crate `apkaudio_trunk_sim`: modules `roster`, `self_test`, `sim`, `validate`, `voice`, `voice_wire`, `places`, `worker`; `Settings`, `run_trunk_sim_agent`, `CONFIG_INI`, `TOKEN`.

## Container and build

| Item | Contract | Kept by |
|---|---|---|
| Compose | project `apk-audio`, service `trunk_sim`, container `Plugin-TRUNK_SIM`, profile `intercom`, extends `plugin-host` | `Docker/docker-compose.yml` |
| Labels | `audio.apk.raise`, `audio.apk.serves`, `audio.apk.purpose` (with `.what`, `.why`), `audio.apk.endpoint.1` | `Docker/docker-compose.yml` |
| From `plugin-host` | host network, all capabilities dropped, read-only root, `/tmp` tmpfs, volumes `apk-audio-logs` on `/logs` and `apk-audio-mac-lookup-cache` on `/var/lib/apkaudio/mac`, healthcheck `apk-plugin-health` | `DISCOVERY.Engine/Docker/plugin-base.yml` |
| Environment from `plugin-host` | `MQTT_HOST` (from `APK_BAREMETAL_MQTT_HOST`, default `127.0.0.1`), `MQTT_PORT` (from `APK_BAREMETAL_MQTT_PORT`, default `1883`), `APK_MQTT_USERNAME`, `APK_MQTT_PASSWORD`, `APK_NODE`, `APK_IMAGE_REV` | `DISCOVERY.Engine/Docker/plugin-base.yml` |
| CI | reusable workflow `APK.plugin.SDK/.github/workflows/plugin-ci.yml@sdk-v2.5` | `.github/workflows/ci.yml` |

Environment added here: `APK_TRUNK_SIM_PROTOCOLS`, `APK_TRUNK_CASTER_WB`, `APK_TRUNK_SIM_VOICE`; command `apk-trunk_sim`.

## Self-test checks

Names in the report, kept by `SRC/src/self_test.rs`: `landing_spots_build`, `config_section_still_names_this_module`, `the_compiled_in_config_parses`, `a_line_applies_only_when_both_copies_arrive`, `the_protocols_come_off_the_casters_frames`, `a_voice_cut_reassembles`, `espeak_ng_speaks`. The exported entry is `self_test_json(depth_word)`.

## Log lines and problem records (shared runner)

| Topic | Retained | Content | Kept by (engine tree) |
|---|---|---|---|
| `APK.audio/System/Log/trunk_sim/{level}` | no | contract `LogLine` | `DISCOVERY.Engine/SRC/RUNNER/src/report.rs:5`, `:273` |
| `APK.audio/System/Problems/trunk_sim/{key}` | yes, cleared when the fault ends | contract `ProblemRecord` | `DISCOVERY.Engine/SRC/RUNNER/src/report.rs:177`, `:185` |

## Audit coverage

Line-by-line contract audit. Blank lines, punctuation-only lines, comment lines, Rust `use` lines and `#[cfg(test)]` modules were filtered out before reading; their contents are not audited.

Read: `Docker/docker-compose.yml`, `.github/workflows/ci.yml`, `SRC/Cargo.toml`, `agent.toml`, `config.ini`, `gui/manifest.json`, `src/bin/apk-trunk_sim.rs`, `lib.rs`, `places.rs`, `roster.rs`, `self_test.rs`, `sim.rs`, `validate.rs`, `voice.rs`, `voice_wire.rs`, `worker.rs`.

Not read: `SRC/gui/trunk_sim/trunk_sim.json` (panel template), `README.md` and other `Documentation/` pages, lock files, pictures, binary and MIB fixtures, `.gitignore`.

The runner line references under `DISCOVERY.Engine/SRC/RUNNER/` belong to another repository. Only those lines and their neighbours were checked, not that whole source.

*Part of APK.audio. MIT Licence.*
