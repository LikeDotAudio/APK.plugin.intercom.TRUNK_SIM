# APK:plugin:TRUNK_SIM

**Documentation:** [Manual](Documentation/%F0%9F%A7%A9Manual%20and%20Artifacts/MANUAL.md) · [Contracts](Documentation/%F0%9F%A4%9DStandards%20and%20Protocols/CONTRACTS.md) · [Character](Documentation/%F0%9F%8F%9BPhilosophy/CHARACTER.md) · [Development ideas](Documentation/%F0%9F%92%A1Notes%20and%20Ideas/DEVELOPMENT-IDEAS.md)

Trunk-Caster's intercom **frame simulators** on the plugin SDK (ROAD-3440). One container hosts a
simulator for every protocol the caster has frames of. Each one speaks Ward-Beck lines to the caster
over TCP and applies a line only when its MQTT twin on the APK broker agrees. Rewritten from
frame-sim (`PODS/POD.THICK/INTERCOM.Caster/SRC/TRUNK-SIMULATOR/frame-sim`, kept there as the reference).

**Wiki:** [Documentation/README.md](Documentation/README.md) — principles, architecture, delivery.

| | |
|---|---|
| **Recipe** | `Docker/docker-compose.yml` — no Dockerfile: it runs a binary from the shared plugin image built by `PODS/POD.THICK/DISCOVERY.Engine/Docker/Dockerfile`, extending `plugin-host` in `DISCOVERY.Engine/Docker/plugin-base.yml` |
| **Source** | `SRC/` — crate `apkaudio-trunk_sim`, a member of the `DISCOVERY.Engine/SRC` workspace (as `members/PLUGIN.TRUNK_SIM`) that also builds from this repository alone; bin `apk-trunk_sim` (`apk_plugin_runner::main!(token = "trunk_sim", lib = apkaudio_trunk_sim, run = [run_trunk_sim_agent], panels = [trunk_sim])`). Modules: `roster.rs` (which frames, off the bus), `sim.rs` (one protocol's matrices), `validate.rs` (double validation), `worker.rs` (one protocol's thread and Ward-Beck session), `voice.rs` (the frames' voices), `voice_wire.rs` (the chunk on the wire, the caster's own module copied), `places.rs` (sites for saying them) |
| **Container** | `Plugin-TRUNK_SIM`, command `apk-trunk_sim` |
| **Profile** | `intercom` (`raise = compose`: up while its stack is up) |
| **Network** | host — the caster's Ward-Beck port is on this machine (`caster = 127.0.0.1:7879`) |
| **Capability** | none (`cap_drop: ALL` from the base): one outbound TCP session per protocol, and the broker |
| **Talks to** | the broker (a second session for the voices); the caster plugin (PLUGIN.TRUNK_CASTER) on its Ward-Beck TCP port; `espeak-ng` (in the shared plugin image) when `voice = on` |
| **Bus token** | `trunk_sim` (`apkaudio_contracts::trunk::SIM_TOKEN`) — contract `contracts/TRUNK.md` |
| **CI** | `.github/workflows/ci.yml` → `LikeDotAudio/APK.plugin.SDK` `plugin-ci.yml@sdk-v0.9` (cargo test + clippy alone, api shape, compose config). Fails standalone until an SDK publish carries the `trunk` contract; builds in the monorepo through the engine's `[patch]` |

## On the bus

| Topic under `APK.audio/System/Protocols/` | Retained | Direction | What |
|---|---|---|---|
| `trunk/Frame/{frame}` | yes | heard | the caster's per-frame documents (contracts 0.8.0): **the roster**. Each one's `device` names its `protocol`, `site`, `user_ports`, `casters`; a protocol is simulated because the caster has frames of it. Only the `device` is decoded (the folded trunks, connections and crosspoints are skipped). Empty, or no `device` = not a frame to host |
| `trunk/Device/Frame/{frame}` | yes | heard | the same from a 0.7.0 caster, the Frame document bare; read for one release and ignored once a `trunk/Frame/…` document was heard (a 0.8.0 caster erases these on start) |
| `trunk/incoming/state` | yes | heard | `unavailable` (the caster's last will) = host nothing until it is back |
| `trunk_sim/{protocol}/Frames/line` | no | heard | the MQTT twins of the Ward-Beck lines, ONE batch per protocol per flush `{"lines": {"<frame>": [...]}}` (contracts 0.7.0); each line validated on its own, each frame's in order |
| `trunk_sim/{protocol}/Frame/{frame}/line` | no | heard | the same from a 0.6.0 caster, a batch per frame `{"lines": [...]}`; read for one release |
| `trunk_sim/{protocol}/Frames/state` | yes, coalesced: at most once per `state_coalesce_ms` (1 s) per protocol, when any frame changed | said | **ProtocolState** `{wire_version, protocol, frames: {<frame>: SimFrame}}`, every hosted frame (SimFrame `{wire_version, protocol, frame, site, closed[{input, output}], checked_in_at, applied, rejects}`); erased when the protocol hosts nothing. On hosting a frame the sim erases its 0.6.0 `…/Frame/{frame}/state` once |
| `trunk_sim/{protocol}/Frames/ack` | no, batched: one message per protocol once its oldest ack waited `batch_ms` (100 ms) or it holds `batch_max` (200) entries; the last partial batch always goes | said | the applied lines per frame, `{"acks": {"<frame>": [...]}}` (contracts 0.7.0), one entry per applied line |
| `trunk_sim/{protocol}/Frame/{frame}/reject` | no | said | `reason\|line`: `only via ward-beck`, `only via mqtt`, `no such port` |
| `trunk_sim/Device/{protocol}/{field}` | no, every `restate_s` | said | the protocol as a device: `name model protocol status caster frames frame_ids closed applied validated rejects waiting checked_in_at last_online`. Panel `Gui/Panels/trunk_sim-<protocol>` (`SRC/gui/trunk_sim/trunk_sim.json`), presence `APK.audio/Discovery/trunk_sim/trunk_sim:<protocol>` |
| `trunk/Site/{slug}` | yes | heard (voices on) | where a site is (country, continent), for saying it; replaces frame-sim's GET of `/api/sites` |
| `trunk_sim/{protocol}/Frame/{frame}/voice1` and `voice5` | no | said (voices on) | one voice chunk, `V1\|id\|cut\|index\|total\|8000\|crc32\|kind\|text b64\|pcm b64\|sent_ms` (contracts/TRUNK.md); both cuts of each saying sent at once, each chunk as its audio has played, on a broker session of their own; `voice_faults` of them damaged or dropped |
| `config`, `incoming/{state,detail,api}`, `selftest*`, `telemetry` | as every plugin | said | the runner's; `detail` lists the protocols hosted, `partial` while none; with voices on, frames talking, sayings, chunks, kB, dropped, damaged |

**Ward-Beck (TCP, `caster`)**, one session per protocol, as frame-sim:
- **On connect:** a `CHECKIN` for `<protocol>-*`, then each hosted frame's full check-in.
- **On each line:** an applied `CLOSE`/`OPEN` line is echoed back.
- **Every `checkin_s`:** a full check-in for every frame (a `CHECKIN` line plus one `CLOSE` line per closed crosspoint).

## Voices

Every hosted frame says what it is (frame, site, country, continent, airport, protocol, simulator)
when first hosted, then, while it carries a connection, says its connections from and to, round
robin, in its country's accent (`espeak-ng`; tones when it is missing). Each saying is cut into
1 s and 5 s chunks sent at the same time; PLUGIN.TRUNK_CASTER (`voices.rs`) puts them back together
second by second, correcting a damaged or dropped 1 s chunk from the 5 s cut, and keeps each
frame's newest recording as `TRUNK-USAGE/voices/<frame>-<kind>.wav` with a line in `voices.jsonl`.

**Off by default** (`voice = off`, `APK_TRUNK_SIM_VOICE=on` turns it on). Measured 2026-10-31 with
the caster's 710 frames: 498 frames talking put **17.4 MB/s** on the APK broker (522 MB in 30 s,
15,418 chunks), and Node-BareMetal's `mqtt-store` logs every byte of it. The caster reassembled
1,602 recordings in that run, 0 seconds lost. Tunables: `voice_faults` (0.05), `voice_pace` (1.0),
`voice_gap_ms` (600), `voice_synth_parallel` (4).

## Try it

```sh
cd PODS/POD.THICK/DISCOVERY.Engine/SRC
cargo test -p apkaudio-trunk_sim
cargo clippy -p apkaudio-trunk_sim --no-deps --all-targets -- -D warnings
COMPOSE_PROFILES=intercom docker compose -f 'PODS/POD.THICK/DISCOVERY.Engine/Docker/docker-compose.yml' up -d trunk_sim
mosquitto_sub -v -t 'APK.audio/System/Protocols/trunk_sim/#'
# voices, briefly (see the load above):
APK_TRUNK_SIM_VOICE=on COMPOSE_PROFILES=intercom docker compose -f 'PODS/POD.THICK/DISCOVERY.Engine/Docker/docker-compose.yml' up -d trunk_sim
docker exec Plugin-TRUNK_CASTER tail -2 /var/lib/apkaudio/trunk/TRUNK-USAGE/voices/voices.jsonl
```

## Not yet

- **Standalone CI:** it fails until the next SDK publish carries the `trunk` contract.

<!-- wiki:smoke -->
**Smoke test** — ✅ PASS 2/2 since 2026-10-31 13:49 EDT — [results](Documentation/%F0%9F%A7%A9Manual%20and%20Artifacts/SMOKE.md)
<!-- /wiki:smoke -->
