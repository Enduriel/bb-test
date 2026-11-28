//! bb-test: runs Battle Brothers mod tests (docs/format.md) on the modern engine or on
//! the original game.

mod collector;
mod interrupt;
mod launch;
mod modern;
mod mods;
#[cfg(target_os = "linux")]
mod original;
mod run;
mod shots;

use std::path::PathBuf;
use std::process::ExitCode;

use launch::Engine;

const USAGE: &str = "\
usage: bb-test run TEST_OR_FOLDER... [options]
       bb-test restore [--data DIR]

run: runs the tests and reports a verdict for each.
restore: puts back what an interrupted run of the original left changed in the
         game's folder, settings and saves (each run also does this before it starts).

options:
  --engine E        modern (default): the modern engine's bb; original: the original
                    game (Linux, through Steam's Proton; Steam must be running); both:
                    the original, then bb, and each test's output compared between them
  --divergences F   with --engine both: the known differences between the engines
                    (lines `test | key | reason`, docs/format.md); repeatable
  --bb PATH         the bb executable (default: bb beside bb-test, else on PATH)
  --data DIR        the game's folder or its data folder (default: BB_DATA_DIR, else
                    Steam's install)
  --mod ZIP|NAME    a mod to load: a zip's path, or an installed mod in the data folder
                    by file name or unique prefix; repeatable. Modern Hooks is added from
                    the data folder when not named
  --out DIR         where each launch's files go (default: bb-test-out)
  --timeout SECS    for every launch (default: the tests' own, else 300 menu, 600 campaign)
  --window          show bb's window (Linux default: a headless gamescope when installed)
  --size WxH        the game's screen (default 1280x720)
  --bless           write each passing test's output as its .expected.txt
  --vanilla-fixes   let bb fix bugs in the game's scripts (off by default, so the
                    output compares with the original's)

The original runs hidden and muted, with every installed mod but Modern Hooks held aside
and the mods named copied in; data/, config.cfg and savegames/ are put back as they were
and checked afterwards. Runs of the original and headless runs of bb take turns with
every other run on the machine.
";

fn main() -> ExitCode {
	let args: Vec<String> = std::env::args().skip(1).collect();
	let result = match args.first().map(String::as_str) {
		Some("restore") => restore(&args[1..]).map(|()| true),
		_ => parse(&args).and_then(|options| run::run(&options)),
	};
	match result {
		Ok(true) => ExitCode::SUCCESS,
		Ok(false) => ExitCode::from(1),
		Err(_) if interrupt::interrupted() => {
			eprintln!("bb-test: interrupted; the launch was ended");
			ExitCode::from(130)
		}
		Err(e) => {
			eprintln!("bb-test: {e}");
			ExitCode::from(2)
		}
	}
}

fn parse(args: &[String]) -> Result<run::Options, String> {
	let mut args = args.iter();
	match args.next().map(String::as_str) {
		Some("run") => {}
		Some("-h" | "--help") | None => return Err(USAGE.to_string()),
		Some(other) => return Err(format!("unknown command {other}\n\n{USAGE}")),
	}
	let mut tests = Vec::new();
	let (mut bb, mut data, mut out, mut timeout, mut size) = (None, None, PathBuf::from("bb-test-out"), None, (1280, 720));
	let (mut mods, mut window, mut bless, mut vanilla_fixes, mut engine) = (Vec::new(), false, false, false, "modern".to_string());
	let mut divergences = Vec::new();
	while let Some(arg) = args.next() {
		let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value"));
		match arg.as_str() {
			"--engine" => engine = value()?.clone(),
			"--divergences" => divergences.push(PathBuf::from(value()?)),
			"--bb" => bb = Some(PathBuf::from(value()?)),
			"--data" => data = Some(PathBuf::from(value()?)),
			"--mod" => mods.push(value()?.clone()),
			"--out" => out = PathBuf::from(value()?),
			"--timeout" => timeout = Some(value()?.parse().map_err(|_| "--timeout SECS")?),
			"--size" => {
				let v = value()?;
				size = v
					.split_once('x')
					.and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
					.ok_or_else(|| format!("--size WxH, not {v}"))?;
			}
			"--window" => window = true,
			"--bless" => bless = true,
			"--vanilla-fixes" => vanilla_fixes = true,
			flag if flag.starts_with("--") => return Err(format!("unknown option {flag}\n\n{USAGE}")),
			path => tests.push(PathBuf::from(path)),
		}
	}
	if tests.is_empty() {
		return Err(format!("no tests named\n\n{USAGE}"));
	}
	let data = find_data(data)?;
	let mods = mods::resolve(&mods, Some(&data))?;
	let modern = |data: PathBuf| -> Result<Engine, String> {
		let display = if !window && cfg!(target_os = "linux") && on_path("gamescope").is_some() {
			modern::Display::Gamescope
		} else {
			modern::Display::Window
		};
		let bb = match &bb {
			Some(bb) => bb.clone(),
			None => default_bb().ok_or("no bb found beside bb-test or on PATH: name it with --bb")?,
		};
		Ok(Engine::Modern(modern::Modern { bb, data, display, size, vanilla_fixes }))
	};
	let engines = match engine.as_str() {
		"modern" => vec![modern(data)?],
		"original" => {
			for (given, flag) in [(window, "--window"), (vanilla_fixes, "--vanilla-fixes"), (bb.is_some(), "--bb")] {
				if given {
					return Err(format!("{flag} is for the modern engine"));
				}
			}
			vec![original(&data, size)?]
		}
		"both" => {
			if bless {
				return Err("--bless records one engine's output: name it with --engine".to_string());
			}
			vec![original(&data, size)?, modern(data)?]
		}
		other => return Err(format!("--engine modern, original or both, not {other}")),
	};
	if !divergences.is_empty() && engines.len() < 2 {
		return Err("--divergences lists differences between the engines: it needs --engine both".to_string());
	}
	Ok(run::Options { tests, engines, divergences, mods, out, timeout, bless })
}

fn find_data(data: Option<PathBuf>) -> Result<PathBuf, String> {
	Ok(bb_test_core::install::Lookup::from_env(data, None)
		.find()
		.map_err(|e| format!("{e}\nName the game's folder with --data."))?
		.data_dir)
}

#[cfg(target_os = "linux")]
fn original(data: &std::path::Path, size: (u32, u32)) -> Result<Engine, String> {
	if on_path("gamescope").is_none() {
		return Err("the original runs in a headless gamescope, which isn't installed".to_string());
	}
	let steam = bb_test_core::install::steam_client_dir().ok_or("Steam's folder wasn't found (name it with BB_STEAM_DIR)")?;
	Ok(Engine::Original(Box::new(original::Original::new(data, &steam, size)?)))
}

#[cfg(not(target_os = "linux"))]
fn original(_data: &std::path::Path, _size: (u32, u32)) -> Result<Engine, String> {
	Err("bb-test runs the original only on Linux so far".to_string())
}

fn restore(args: &[String]) -> Result<(), String> {
	let data = match args {
		[] => None,
		[flag, dir] if flag == "--data" => Some(PathBuf::from(dir)),
		_ => return Err(USAGE.to_string()),
	};
	match original(&find_data(data)?, (0, 0))? {
		#[cfg(target_os = "linux")]
		Engine::Original(original) => original.restore(),
		_ => unreachable!("original() gives the original"),
	}
}

fn default_bb() -> Option<PathBuf> {
	let name = format!("bb{}", std::env::consts::EXE_SUFFIX);
	let beside = std::env::current_exe().ok()?.with_file_name(&name);
	if beside.is_file() { Some(beside) } else { on_path(&name) }
}

fn on_path(name: &str) -> Option<PathBuf> {
	std::env::split_paths(&std::env::var_os("PATH")?).map(|dir| dir.join(name)).find(|p| p.is_file())
}
