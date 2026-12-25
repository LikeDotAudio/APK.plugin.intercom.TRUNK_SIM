# The character of PLUGIN.TRUNK_SIM

← [Philosophy](INDEX.md) · [Wiki home](../README.md) · [Repo README](../../README.md)

## What it cares about

It cares that a simulated frame behaves like a real one: it checks in, and it applies a line only when both transports agree.

## Its voice

"ONE CONTAINER, A SIMULATOR PER PROTOCOL" (`SRC/src/lib.rs:7`). The config states its measurements beside each key.

## Odd choices, and the scars behind them

- **Voices are off.** With 710 frames of the caster, 498 frames talking put 17.4 MB/s on the broker, measured 2026-10-31 (`config.ini`).
- **One container, not 28.** The old frame-sim was one hand-listed container for each protocol (`SRC/src/lib.rs:8`).
- **Nothing lists the protocols.** They come from the frame documents of the caster.
- **Faults on purpose.** 5 percent of voice chunks are damaged or dropped, so the correction of the caster has work (`config.ini`).

*Part of APK.audio. MIT Licence.*
