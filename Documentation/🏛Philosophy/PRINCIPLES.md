# Principles PLUGIN.TRUNK_SIM keeps

Each rule is pointed at the code that keeps it; where the code bends one, it says so. Ecosystem
rules live in the root: [Doctrine](../../../../../../Documentation/%F0%9F%8F%9BPhilosophy/Doctrine/readme.Doctrine.md),
[Dockers](../../../../../../Documentation/%F0%9F%8F%9BPhilosophy/Dockers/readme.Dockers.md).

← [Philosophy](INDEX.md) · [Repo README](../../README.md)

| Principle | Kept by |
|---|---|
| **No hard-coded protocol list.** What is simulated is read off the caster's retained frames; config only narrows it. | [`roster.rs`](../../SRC/src/roster.rs) `Roster::hosted`; test `the_protocol_set_is_read_off_the_retained_frames`; self test `the_protocols_come_off_the_casters_frames`. |
| **Unreachable is dead.** The caster's last will (`trunk/incoming/state = unavailable`) empties every simulator; an erased frame document unhosts that frame and erases its state. | `reconcile` in [`lib.rs`](../../SRC/src/lib.rs); `ProtocolSim::host` in [`sim.rs`](../../SRC/src/sim.rs). |
| **A line is believed only twice.** A CLOSE/OPEN applies when the TCP copy and the MQTT twin agree within `validate_ms`; a lone copy is reported, not applied. | [`validate.rs`](../../SRC/src/validate.rs); test `a_line_is_applied_only_when_both_copies_arrived`; self test `a_line_applies_only_when_both_copies_arrive`. |
| **The wire is the contract's.** The Ward-Beck line, ports and topics come from `apkaudio_contracts::trunk`, never spelled here. | [`sim.rs`](../../SRC/src/sim.rs) `valid_port`; [`worker.rs`](../../SRC/src/worker.rs). |
| **One container, one mailbox.** Every protocol is a device under the one token, not 28 containers fighting over `trunk_sim/incoming/state`. | `Device/<protocol>` in [`worker.rs`](../../SRC/src/worker.rs); [`Docker/docker-compose.yml`](../../Docker/docker-compose.yml). |
| **Tunables live in `config.ini`**, and only keys a named function reads; the runner's keys are skipped by name. | [`SRC/config.ini`](../../SRC/config.ini); `Settings::from_ini`; test `a_missing_wrong_or_unread_tunable_is_named`. |
| **Least privilege.** No capability: outbound TCP and the broker only. | [`Docker/docker-compose.yml`](../../Docker/docker-compose.yml). |
| **Builds from its own repository.** The SDK by tag. | [`SRC/Cargo.toml`](../../SRC/Cargo.toml). |
