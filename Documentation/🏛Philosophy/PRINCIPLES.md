# Principles PLUGIN.TRUNK_SIM keeps

Each rule is pointed at the code that keeps it; where the code bends one, it says so. Ecosystem
rules live in the root: [Doctrine](../../../../../../Documentation/%F0%9F%8F%9BPhilosophy/Doctrine/readme.Doctrine.md),
[Dockers](../../../../../../Documentation/%F0%9F%8F%9BPhilosophy/Dockers/readme.Dockers.md).

← [Philosophy](INDEX.md) · [Repo README](../../README.md)

| Principle | Kept by |
|---|---|
| **Builds from its own repository.** No `../` path, no inherited field; the SDK by tag. | [`SRC/Cargo.toml`](../../SRC/Cargo.toml); CI `.github/workflows/ci.yml`. |
| **Tunables live in `config.ini`**, and only keys a named function reads. | [`SRC/config.ini`](../../SRC/config.ini); `Settings::from_ini` in [`lib.rs`](../../SRC/src/lib.rs); test `a_missing_or_wrong_tunable_is_named_not_guessed`. |
| **A self test is a floor.** The crate proves its own mailbox and config section without a broker. | [`self_test.rs`](../../SRC/src/self_test.rs). |
| **Least privilege.** No capability beyond the base's `cap_drop: ALL`. | [`Docker/docker-compose.yml`](../../Docker/docker-compose.yml). |
| **A plugin says what it is.** `audio.apk.purpose` labels, read by DockTor. | `labels:` in the compose file. |

_Replace and extend this table with the rules this plugin keeps, each pointed at its code._
