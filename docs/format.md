# The test format

A bb-test test is a Squirrel script that runs inside the game, through the game's own
API, and logs what it finds as `PROBE` lines. The same file runs unchanged on the
original game and on the modern engine, so the two can be compared line by line.

## Test files

A test is a `.nut` file with a `// mode:` line. Files beside it with the same stem
belong to it:

| File | What it is |
| --- | --- |
| `name.nut` | The test. |
| `name.js` | Its UI part (see "UI parts"). |
| `name.setup.nut` | Runs before a campaign test's campaign starts, e.g. to set a mod's settings. |
| `name.preload.nut` | Runs in the harness's preload, before the game's states start: hooks, persisted state. |
| `name.expected.txt` | Its expected output. With one, the test passes only if its output matches. |

`bb-test run` takes test files and folders. A folder is searched recursively, and each
test in it is named by its path below the folder, without `.nut` (`menu/math`). Its other
`.nut` files, without a `// mode:` line (helpers the tests share), are left alone. A test
named directly is named by its stem, and a file named directly must be a test.

### Header lines

Header lines are comments at the start of a line, anywhere in the file:

```squirrel
// mode: campaign seed=my-seed
// mods: mod_msu, mod_swifter
// compare: subset
// timeout: 900
```

- `// mode: menu`: the test runs at the main menu.
- `// mode: campaign [seed=S]`: the test runs once a new campaign with seed `S` (default
  `probe`) has started: the world is up and paused, the first player banner, default
  settings. The campaign never autosaves, and `updateAchievement` does nothing in it, so a test never changes the player's achievements.
- `// mods: ID, ...`: the Modern Hooks ids of the mods the test needs. The test fails if one
  isn't loaded. Which mods a run loads is the runner's choice (`--mod`).
- `// compare: exact` (default) or `subset`: with `subset`, the output may have lines the
  expected output doesn't (a coverage check).
- `// timeout: SECS`: how long its launch may take (default 300 menu, 600 campaign).

## Writing a test

The harness is `::BbTest` (`::BbProbe` is the same table, for tests written for the
earlier probe runners).

```squirrel
// mode: menu
local t = ::BbTest;
t.p("floor", @() ::Math.floor(2.5));            // PROBE floor = float 2
t.log("count", 3);                              // PROBE count = integer 3
t.check("hooks", @() ::Hooks.hasMod("mod_msu"), true);
t.out("dump", someLongText);                    // any length
```

- `log(key, value)` logs `PROBE key = <type> <value>`, the type as `typeof` gives it.
- `p(key, function)` logs what the function returns, or the error it throws as the
  string `ERROR <error>`.
- `check(key, function, expected)` is `p()`, and the test fails unless the value has the
  expected type and value.
- `out(key, text)` logs a string of any length. The game's logger cuts messages at about
  3000 bytes; `out` splits long ones and the runner joins them again. The key can't
  contain spaces.
- A test that has to watch the game over time sets `::BbTest.DeferDone = true`, continues
  from scheduled events, and ends the run with `::BbTest.done()`. Each callback should
  check that the state it waits for has arrived, and schedule itself again if not: never
  assume time has passed.

### Output

Every value is **typed**: `PROBE key = <type> <value>`, where the type is one of `null`,
`integer`, `float`, `bool`, `string`, `table`, `array`, `function`, `class`, `instance`,
`generator`, `userdata` or `thread`. A line without one fails the test. Typed values show
the differences between an integer and a float that the bare text hides, e.g. `2` and
`2.0`.

Lines are compared by key, with whitespace runs collapsed; a key logged more than once
is compared value by value, in order. Keep them comparable:

- One key per check, and stable keys.
- No `<` or `>` in values: the original's `log.html` mangles them.
- No raw ids or addresses: entity ids come from a global counter and tile ids are memory
  addresses. Log relative values, or check a property.
- No timestamps, and no floats with noise.
- Seed everything random with `::Math.seedRandom(n)` before it rolls.
- Read modded enums at run time, not from source.

### Log windows

To compare what gets logged, open a window: log `PROBE_LOG <key>`, and every row
logged after it up to the next `PROBE` line, by the scripts or the engine, becomes
`PROBE <key> log = <n> rows` and `PROBE <key> log <i> = <level> <tag> <text>`. A
window with no rows checks that nothing is logged. Uncaught script errors' rows aren't
part of a window.

```squirrel
::logInfo("PROBE_LOG add twice");
t.p("add twice", @() e.addSprite("x").Visible);
```

## UI parts

`name.js` runs in the game's UI page once the Squirrel part has returned. It is ES5:
the original's UI is an old WebKit.

```js
BbTest.run = function ()
{
	BbTest.send("title", document.title);   // PROBE title = string <the text>
	BbTest.done();
};
```

- `BbTest.send(key, text)` sends a text of any size. Sends arrive in order.
- `BbTest.done()` ends the run once every send has arrived. Only one side may end the run:
  with a UI part, leave `::BbTest.done()` to the JS.
- `BbTest.snapshot(root, options)` returns the element tree under `root` as JSON, with
  each element's attributes, own text, layout box and computed style.
- `BbTest.shot(name, then)` asks the runner for a screenshot of the game's screen, saved
  as `shots/<name>.png` in the launch's folder (`name`: letters, digits, `_`, `-`, `.`),
  then calls `then(null)`, or `then(reason)` if none could be taken. The game keeps
  running meanwhile. Screenshots are taken on the original game (Linux); on the modern
  engine `then` gets the reason. A screenshot isn't part of the test's output.

A test with a UI part runs in a launch of its own.

## Runs and launches

Tests of the same mode and seed share one game launch. Each runs in its own function
and `try`, behind a `PROBE_SECTION <name>` line, so one that fails can't hide the
others; a test that throws gets a `PROBE_SECTION_FAIL <error>` line, which fails it. A
test still sees the game as the tests before it in the launch left it, so a campaign
test that changes the world should be the last of its group, or run alone. Tests with a
UI part, setup or preload files, or `DeferDone` run in a launch of their own.

A test may log its own `PROBE_SECTION <name>` line again (tests written for the earlier
runners did, from a callback): its later lines continue its section.

## Results

A test fails when:

- its launch didn't finish (a timeout, or the game exited),
- it threw, or a `check` failed, or a mod it needs isn't loaded,
- a line has no type,
- its output doesn't match its `.expected.txt`.

`--bless` writes each test's output as its `.expected.txt`, for the tests that pass
otherwise: a failing test's output is never recorded, and the test still fails. Script
errors from the tests' start to the end are listed with the launch, but don't fail a
test: games with mods log harmless ones.

## Divergences

When the same test's output is compared between the two engines, known and accepted
differences are listed in a `divergences.txt`, one per line:

```
# test | key | reason
menu/vm | int max plus 1 | 64-bit integers: no wrap at 2^31
menu/natives | native * | coverage: natives the original binds that we don't yet
```

A key with one `*` matches every key with that prefix and suffix. A listed key that
matches again fails the comparison, and so does a `*` entry that matches no difference,
so the list stays current.
