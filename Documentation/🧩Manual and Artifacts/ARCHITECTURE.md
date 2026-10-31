# Architecture of PLUGIN.TRUNK_SIM

← [Manual and Artifacts](INDEX.md) · [Repo README](../../README.md)

| Part | File | What |
|---|---|---|
| Entry point | `SRC/src/bin/apk-trunk_sim.rs` | `apk_plugin_runner::main!(…, panels = [trunk_sim])` — the runner owns the session, last will, `config`, `incoming/api`, self test, health file and the panel book. |
| Agent | `SRC/src/lib.rs` `run_trunk_sim_agent` | One broker session: subscribes the caster's frames, its state and every sim line; `reconcile` starts, re-hosts or ends a protocol thread; restates `incoming/state`/`detail`. |
| Roster | `SRC/src/roster.rs` | per-frame documents (`trunk/Frame/{frame}`, their `device`; 0.7.0 `Device/Frame` for one release) → `FrameInfo`; the hosted set per protocol (`protocols`, `max_frames`). |
| Simulator | `SRC/src/sim.rs` `ProtocolSim` | One protocol's frames: matrices, names, applied/rejects; what a line does; check-in lines; the SimFrame document and device fields. |
| Validation | `SRC/src/validate.rs` | The two-transport pairing, ported from the Trunk-Caster SDK's `mqtt::Validator`. |
| Protocol thread | `SRC/src/worker.rs` | Its own Ward-Beck TCP session (announce, check-ins, echoes, reconnect with backoff), the MQTT twins from the agent, ack/reject/state, device fields and presence. |
| Panel | `SRC/gui/manifest.json`, `SRC/gui/trunk_sim/trunk_sim.json` | `device_depth 1`: one panel per protocol, `Gui/Panels/trunk_sim-<protocol>`. |
| Container | `Docker/docker-compose.yml` | `extends: plugin-host`, profile `intercom`, no capability. |

## Bus

Token `trunk_sim`; the topic table is in the [README](../../README.md#on-the-bus) and the contract
`contracts/TRUNK.md`. Frame-sim's private root `trunk-caster/<protocol>/<frame>/…` is gone: the MQTT
twin is `trunk_sim/{protocol}/Frames/line|ack` (one batch per protocol, contracts 0.7.0) and `…/Frame/{frame}/reject` on the APK broker.

## From frame-sim

| frame-sim | here |
|---|---|
| one container per protocol (`SIM_PROTOCOL`), 28 hand-listed services | one container; protocols from `trunk/Frame/#` |
| frames learned from the caster's CHECKIN replies to `<protocol>-*` | frames from the retained documents (port counts included); the announce is still sent, the caster's CHECKIN still names a frame's site |
| `SIM_*` environment | `config.ini` `[trunk_sim]`, `APK_TRUNK_SIM_PROTOCOLS` / `APK_TRUNK_CASTER_WB` over it |
| state only in TCP check-ins | also a retained SimFrame per frame |
| voices (espeak-ng), one thread per cut, sites from `GET /api/sites`, on by default | `voice.rs`: one thread per frame sends both cuts merged by due time; sites from retained `trunk/Site/+`; `voice_synth_parallel` espeak-ng at once; the chunk codec is the caster's `sdk/voice.rs` copied (`voice_wire.rs`); off by default (17.4 MB/s measured on the shared broker) |
