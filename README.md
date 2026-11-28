# bb-test

Tests for Battle Brothers mods that run unchanged on the original game and on the
modern engine. A test is a Squirrel script (plus, optionally, a JS part for the UI) that
runs in the game and logs typed `PROBE key = <type> <value>` lines; bb-test launches the
game with the mods you name and a small harness mod, collects each test's lines, and
checks them against the expected output. The format: [docs/format.md](docs/format.md).

```sh
bb-test run tests/ --mod mod_msu --mod dist/mod_mine-1.0.0.zip
bb-test run tests/ --bless          # record each test's output as its .expected.txt
```

The game is found in Steam's libraries, or named with `--data` (or `BB_DATA_DIR`).

Each launch gets its own folder under `--out` (default `bb-test-out`): the mods it
mounted (links), saves, settings and logs. Nothing of the player's install is changed,
and mod settings start at their defaults. `bb`'s fixes of bugs in the game's own scripts
are off, so the output compares with the original's; `--vanilla-fixes` turns them on.

Tests need the game installed: its files can't be shipped, so they can't run in public
CI.

## Status

| Engine | State |
| --- | --- |
| Modern engine (`bb`), any OS | Runs. On Linux in a headless gamescope when installed (`--window` shows it). |
| Original, Linux (Proton) | Not yet. |
| Original, Windows | Not yet. |

Comparing the two engines' output (`divergences.txt`) is in the library, not yet in
the command.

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
