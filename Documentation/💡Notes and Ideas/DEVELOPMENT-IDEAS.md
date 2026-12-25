# Development ideas in PLUGIN.TRUNK_SIM

← [Notes and Ideas](INDEX.md) · [Wiki home](../README.md) · [Repo README](../../README.md)

These are directions that the code and its history show. This page holds no to-do list. Roadmap items live only in the monorepo `roadmap.htm`.

## A test bench for the caster

The simulators let the caster run with hundreds of frames and no hardware.

## Load is a design input

State is coalesced and acks are batched. ROAD-3457 and ROAD-3467 cut the message rate from thousands to a few each second.

## Keep the reference

The older frame-sim in INTERCOM.Caster stays as the reference for the rewrite.

*Part of APK.audio. MIT Licence.*
