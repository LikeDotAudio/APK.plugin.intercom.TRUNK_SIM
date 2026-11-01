// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! `apk-trunk_sim` — Trunk-Caster's frame simulators as one container
//! (`Plugin-TRUNK_SIM`, ROAD-3440): a simulator per protocol the caster has
//! frames of, each a device with its own panel (`panels = [trunk_sim]`).

apk_plugin_runner::main!(token = "trunk_sim", lib = apkaudio_trunk_sim, run = [run_trunk_sim_agent], panels = [trunk_sim], manifest = "agent.toml");
