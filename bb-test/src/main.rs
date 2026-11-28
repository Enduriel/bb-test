//! bb-test: runs Battle Brothers mod tests (docs/format.md) on the modern engine.

mod collector;
mod interrupt;
mod modern;
mod mods;
mod run;

use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "\
usage: bb-test run TEST_OR_FOLDER... [options]

Runs the tests on the modern engine's bb and reports a verdict for each.

options:
  --bb PATH         the bb executable (default: bb beside bb-test, else on PATH)
  --data DIR        the game's folder or its data folder (default: BB_DATA_DIR, else
                    Steam's install)
  --mod ZIP|NAME    a mod to load: a zip's path, or a mod in the data folder by file
                    name or unique prefix; repeatable. Modern Hooks is added from the
                    data folder when not named
  --out DIR         where each launch's files go (default: bb-test-out)
  --timeout SECS    for every launch (default: the tests' own, else 300 menu, 600 campaign)
  --window          show bb's window (Linux default: a headless gamescope when installed)
  --size WxH        the window's size (default 1280x720)
  --bless           write each passing test's output as its .expected.txt
  --vanilla-fixes   let bb fix bugs in the game's scripts (off by default, so the
                    output compares with the original's)
";

fn main() -> ExitCode {
	let args: Vec<String> = std::env::args().skip(1).collect();
	match parse(&args).and_then(|options| run::run(&options)) {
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
	let (mut mods, mut window, mut bless, mut vanilla_fixes) = (Vec::new(), false, false, false);
	while let Some(arg) = args.next() {
		let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value"));
		match arg.as_str() {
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
	let display = if !window && cfg!(target_os = "linux") && on_path("gamescope").is_some() {
		modern::Display::Gamescope
	} else {
		modern::Display::Window
	};
	let bb = match bb {
		Some(bb) => bb,
		None => default_bb().ok_or("no bb found beside bb-test or on PATH: name it with --bb")?,
	};
	let data = bb_test_core::install::Lookup::from_env(data, None)
		.find()
		.map_err(|e| format!("{e}\nName the game's folder with --data."))?
		.data_dir;
	let mods = mods::resolve(&mods, Some(&data))?;
	let engine = modern::Modern { bb, data, display, size, vanilla_fixes };
	Ok(run::Options { tests, engine, mods, out, timeout, bless })
}

fn default_bb() -> Option<PathBuf> {
	let name = format!("bb{}", std::env::consts::EXE_SUFFIX);
	let beside = std::env::current_exe().ok()?.with_file_name(&name);
	if beside.is_file() { Some(beside) } else { on_path(&name) }
}

fn on_path(name: &str) -> Option<PathBuf> {
	std::env::split_paths(&std::env::var_os("PATH")?).map(|dir| dir.join(name)).find(|p| p.is_file())
}
