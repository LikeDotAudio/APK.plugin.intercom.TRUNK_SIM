// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! `apk-trunk_sim` — this plugin as its own container. The runner connects with
//! a last will, publishes config.ini and `incoming/api` retained, answers
//! `outgoing/selftest_run` through `self_test::self_test_json`, keeps the health
//! file and stops cleanly on SIGTERM; `run_trunk_sim_agent` is the rest.

apk_plugin_runner::main!(token = "trunk_sim", lib = apkaudio_trunk_sim, run = [run_trunk_sim_agent]);
