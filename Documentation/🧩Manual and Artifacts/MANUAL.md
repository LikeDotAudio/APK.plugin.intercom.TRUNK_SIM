# PLUGIN.TRUNK_SIM operator manual

← [Manual and Artifacts](INDEX.md) · [Wiki home](../README.md) · [Repo README](../../README.md)

This manual is in ASD-STE100 Simplified Technical English.

## Purpose

This plugin simulates intercom frames for the Trunk-Caster caster. One container hosts a simulator for each protocol. The frames check in and apply crosspoints.

## Before you start

- Start the broker and `PLUGIN.TRUNK_CASTER` first.
- The caster port 7879 must be reachable from this node.

CAUTION: Voices are off by default. They put much data on the broker.

## Start the plugin

1. Open a terminal in the APK.audio monorepo.
2. Start the container:

```sh
COMPOSE_PROFILES=intercom docker compose -f 'PODS/POD.THICK/DISCOVERY.Engine/Docker/docker-compose.yml' up -d trunk_sim
```

3. Subscribe to `APK.audio/System/Protocols/trunk_sim/Device/#`.

## Turn on voices

1. Set `APK_TRUNK_SIM_VOICE=on` before you start the container.
2. Watch the load of the broker.

## Screen description

Each protocol presents its own panel.

![Shipped simulator panel template](../%F0%9F%93%B8Shots/panel.png)

The picture shows the shipped template with no simulator. The Touch Panel Builder draws it.

## Operate

1. Read `frames` to see how many frames the simulator hosts.
2. Read `closed`, `applied`, `validated` and `rejects`.
3. Read `waiting` to see lines that wait for their twin.
4. To host fewer protocols, set `APK_TRUNK_SIM_PROTOCOLS`.

## Troubleshooting

| Problem | Cause | Action |
|---|---|---|
| No frames | The caster published no frame document | Start the caster |
| `rejects` grows with `only via ward-beck` | The MQTT copy is missing | Check the broker |
| `rejects` grows with `only via mqtt` | The TCP copy is missing | Check port 7879 |
| `rejects` shows `no such port` | The line names a port that the frame does not have | Check the command |
| All simulators stop | The caster said `unavailable` | Start the caster again |

## Limits

- The plugin simulates the frames. They carry no real intercom audio.
- The voices need `espeak-ng`. Without it they are tones.

*Part of APK.audio. MIT Licence.*
