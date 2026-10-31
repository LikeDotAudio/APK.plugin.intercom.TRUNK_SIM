# APK:plugin:TRUNK_SIM

Trunk-Caster's intercom **frame simulators** on the plugin SDK (ROAD-3440). One container hosts a
simulator for every protocol the caster has frames of. Each one speaks Ward-Beck lines to the caster
over TCP and applies a line only when its MQTT twin on the APK broker agrees. Rewritten from
frame-sim (`PODS/POD.THICK/INTERCOM.Caster/SRC/TRUNK-SIMULATOR/frame-sim`, kept there as the reference).

**Wiki:** [Documentation/README.md](Documentation/README.md) — principles, architecture, delivery.

| | |
|---|---|
| **Recipe** | `Docker/docker-compose.yml` — no Dockerfile: it runs a binary from the shared plugin image built by `PODS/POD.THICK/DISCOVERY.Engine/Docker/Dockerfile`, extending `plugin-host` in `DISCOVERY.Engine/Docker/plugin-base.yml` |
| **Source** | `SRC/` — crate `apkaudio-trunk_sim`, a member of the `DISCOVERY.Engine/SRC` workspace (as `members/PLUGIN.TRUNK_SIM`) that also builds from this repository alone; bin `apk-trunk_sim` (`apk_plugin_runner::main!(token = "trunk_sim", lib = apkaudio_trunk_sim, run = [run_trunk_sim_agent], panels = [trunk_sim])`). Modules: `roster.rs` (which frames, off the bus), `sim.rs` (one protocol's matrices), `validate.rs` (double validation), `worker.rs` (one protocol's thread and Ward-Beck session) |
| **Container** | `Plugin-TRUNK_SIM`, command `apk-trunk_sim` |
| **Profile** | `intercom` (`raise = compose`: up while its stack is up) |
| **Network** | host — the caster's Ward-Beck port is on this machine (`caster = 127.0.0.1:7879`) |
| **Capability** | none (`cap_drop: ALL` from the base): one outbound TCP session per protocol, and the broker |
| **Talks to** | the broker; the caster plugin (PLUGIN.TRUNK_CASTER) on its Ward-Beck TCP port |
| **Bus token** | `trunk_sim` (`apkaudio_contracts::trunk::SIM_TOKEN`) — contract `contracts/TRUNK.md` |
| **CI** | `.github/workflows/ci.yml` → `LikeDotAudio/APK.plugin.SDK` `plugin-ci.yml@sdk-v0.9` (cargo test + clippy alone, api shape, compose config). Fails standalone until an SDK publish carries the `trunk` contract; builds in the monorepo through the engine's `[patch]` |

## On the bus

| Topic under `APK.audio/System/Protocols/` | Retained | Direction | What |
|---|---|---|---|
| `trunk/Device/Frame/{frame}` | yes | heard | the caster's frames: **the roster**. Each names its `protocol`, `site`, `user_ports`, `casters`; a protocol is simulated because the caster has frames of it. Empty = the frame is gone |
| `trunk/incoming/state` | yes | heard | `unavailable` (the caster's last will) = host nothing until it is back |
| `trunk_sim/{protocol}/Frame/{frame}/line` | no | heard | the MQTT twin of each Ward-Beck line |
| `trunk_sim/{protocol}/Frame/{frame}/state` | yes | said | **SimFrame** `{wire_version, protocol, frame, site, closed[{input, output}], checked_in_at, applied, rejects}`; erased when the frame leaves |
| `trunk_sim/{protocol}/Frame/{frame}/ack` | no | said | the applied line |
| `trunk_sim/{protocol}/Frame/{frame}/reject` | no | said | `reason\|line`: `only via ward-beck`, `only via mqtt`, `no such port` |
| `trunk_sim/Device/{protocol}/{field}` | no, every `restate_s` | said | the protocol as a device: `name model protocol status caster frames frame_ids closed applied validated rejects waiting checked_in_at last_online`. Panel `Gui/Panels/trunk_sim-<protocol>` (`SRC/gui/trunk_sim/trunk_sim.json`), presence `APK.audio/Discovery/trunksim/trunksim:<protocol>` |
| `config`, `incoming/{state,detail,api}`, `selftest*`, `telemetry` | as every plugin | said | the runner's; `detail` lists the protocols hosted, `partial` while none |

**Ward-Beck (TCP, `caster`)**, one session per protocol, as frame-sim:
- **On connect:** a `CHECKIN` for `<protocol>-*`, then each hosted frame's full check-in.
- **On each line:** an applied `CLOSE`/`OPEN` line is echoed back.
- **Every `checkin_s`:** a full check-in for every frame (a `CHECKIN` line plus one `CLOSE` line per closed crosspoint).

## Try it

```sh
cd PODS/POD.THICK/DISCOVERY.Engine/SRC
cargo test -p apkaudio-trunk_sim
cargo clippy -p apkaudio-trunk_sim --no-deps --all-targets -- -D warnings
COMPOSE_PROFILES=intercom docker compose -f 'PODS/POD.THICK/DISCOVERY.Engine/Docker/docker-compose.yml' up -d trunk_sim
mosquitto_sub -v -t 'APK.audio/System/Protocols/trunk_sim/#'
```

## Not yet

- **Voices:** the frames' voices (espeak-ng speech, `voice1`/`voice5` chunks) are not ported. `voice = on` is refused, and `detail` gives the reason.
- **Standalone CI:** it fails until the next SDK publish carries the `trunk` contract.
- **Presence protocol is `trunksim`, not the token:** `topics::is_device_id` refuses `_` before the colon, so no plugin with an underscore in its token can hold presence under its own name. That is a contract gap, left until `contracts/` is free.

<!-- wiki:smoke -->
**Smoke test** — ❌ FAIL 1/2 since 2026-10-31 13:43 EDT — [results](Documentation/%F0%9F%A7%A9Manual%20and%20Artifacts/SMOKE.md)
<!-- /wiki:smoke -->
