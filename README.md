# bb-test

Tests for Battle Brothers mods that run unchanged on the original game and on the
modern engine. A test is a Squirrel script (plus, optionally, a JS part for the UI) that
runs in the game and logs typed `PROBE key = <type> <value>` lines; bb-test launches the
game with the mods you name and a small harness mod, collects each test's lines, and
checks them against the expected output. The format: [docs/format.md](docs/format.md).

```sh
bb-test run tests/ --mod mod_msu --mod dist/mod_mine-1.0.0.zip
bb-test run tests/ --engine original --mod mod_msu   # on the original game
bb-test run tests/ --engine both --divergences tests/divergences.txt
bb-test run tests/ --bless          # record each test's output as its .expected.txt
bb-test restore                     # after an interrupted run of the original (see below)
```

The game is found in Steam's libraries, or named with `--data` (or `BB_DATA_DIR`).

Each launch gets its own folder under `--out` (default `bb-test-out`): the mods it
mounted (links), saves, settings and logs, `results/<test>.txt` (each test's lines),
`shots/` (the screenshots a UI part asked for) and `ended.txt` (`done`, or how the launch
ended instead). On the modern engine nothing of
the player's install is changed, and mod settings start at their defaults. `bb`'s fixes of bugs in the game's own scripts
are off, so the output compares with the original's; `--vanilla-fixes` turns them on.

## The original game

The original has one install, so a run changes it for its time and puts it back: every
installed mod but Modern Hooks is held aside (`_bb_probe_held_mods/` beside `data/`), the
named mods are copied in, the harness is added, and after the run the copies go and the
mods come back. With mods loaded, `savegames/` is snapshotted and put back, and the mods'
settings storages (`MSU#*.sav`) are held aside so mods start at their defaults.
`config.cfg` is put back byte for byte. Each step is recorded before it's taken, so an
interrupted run is put right by the next run before it starts, or by `bb-test restore`.
After every launch, `data/`, `savegames/` and `config.cfg` are checked against how they
were before it; a difference fails the launch's tests and is printed with `!!`.

- The game runs through the Proton build Steam last used, in a headless gamescope, its
  sound sent to a throwaway null sink. Steam must be running.
- Runs take turns with every other run of the game on the machine (a queue in
  `/tmp/bb-probe-queue`); a game the player started is waited for, never stopped.
- Ctrl-C, SIGTERM or a closed terminal ends the launch and puts everything back before
  bb-test exits; so does a failure in bb-test itself.
- Test saves must be named `bb_probe_*`; campaigns never autosave and never report achievements (`updateAchievement` does nothing in a campaign test).

Tests need the game installed: its files can't be shipped, so they can't run in public
CI.

## Status

| Engine | State |
| --- | --- |
| Modern engine (`bb`), any OS | Runs. On Linux in a headless gamescope when installed (`--window` shows it). |
| Original, Linux (Proton) | Runs (`--engine original`): hidden in a headless gamescope, muted. |
| Original, Windows | Not yet. |

`--engine both` runs the tests on the original, then on `bb`, and compares each test's
output between them: a difference fails the test unless a `--divergences` file lists it
(docs/format.md, "Divergences"). Each engine's launches are then under `--out`'s
`original/` and `modern/`.

## Layout

- `bb-test`: the command.
- `bb-test-core`: the format, the harness mod, reading a run's output, comparing.
- `harness/`: the harness mod's fixed files, built into bb-test. Each launch mounts it
  with that launch's tests. It isn't meant to be installed for play.
- `examples/`: example tests.

## Building

```sh
cargo build --release
cargo test
```

## License

AGPL-3.0-or-later; see [LICENSE](LICENSE).
