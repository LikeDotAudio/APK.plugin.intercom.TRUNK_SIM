# Delivery of PLUGIN.TRUNK_SIM

← [Publishing](INDEX.md) · [Repo README](../../README.md)

| | |
|---|---|
| **Image** | `apk-plugins:local`, built once for every plugin by `PODS/POD.THICK/DISCOVERY.Engine/Docker/Dockerfile` (target `plugins`) |
| **Binary** | `/usr/local/bin/apk-trunk_sim` |
| **Started by** | the engine's `Docker/docker-compose.yml` `include:` list, profile `intercom`; `raise = compose` — up while its stack is, the engine does not supervise it |
| **Repository** | its own (private) GitHub repository, a submodule at `PODS/POD.THICK/PLUGINS/PLUGIN.TRUNK_SIM` |
| **CI** | every push: `LikeDotAudio/APK.plugin.SDK` `plugin-ci.yml` — `cargo test` and `clippy` on `SRC/` alone, the api-shape check, `docker compose config` |

Build and start it on this node:

```sh
docker compose -f 'PODS/POD.THICK/DISCOVERY.Engine/Docker/docker-compose.yml' --profile build build
COMPOSE_PROFILES=intercom docker compose -f 'PODS/POD.THICK/DISCOVERY.Engine/Docker/docker-compose.yml' up -d
```

## Releases
- **Released `2.0.0`, tag `v2.0.0`** (2026-11-01, ROAD-3452, the owner's V2) — on `sdk-v2.0` (contracts 2.0.0); every manifest says 2.0.0; GitHub release `v2.0.0`.
