//! Ctrl-C, SIGTERM and SIGHUP (the terminal closed) while a launch runs. The launch runs
//! in a process group of its own (gamescope and the game), which the terminal's Ctrl-C
//! doesn't reach: on one, bb-test ends that group and waits for it before it exits, so
//! the game display is free again when its turn in the game queue goes. Outside a
//! launch, the signals end bb-test as usual.
//!
//! While a run of the original has the player's files moved ([`Shield`]), a signal never
//! ends bb-test: it ends the launch, and bb-test puts everything back before it exits. A
//! second one only stops the launch harder (SIGKILL); it can't cut the cleanup short.
//!
//! On Linux the launch also gets SIGTERM if bb-test dies some other way (SIGKILL, a
//! crash): see [`die_with_parent`].

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

/// The running launch's process group, or 0.
static GROUP: AtomicI32 = AtomicI32::new(0);
static INTERRUPTED: AtomicBool = AtomicBool::new(false);
/// Whether a [`Shield`] is up.
static SHIELDED: AtomicBool = AtomicBool::new(false);

/// The error a launch ends with when interrupted.
pub const INTERRUPTED_ERROR: &str = "interrupted";

/// Whether a Ctrl-C, SIGTERM or SIGHUP came during a launch.
pub fn interrupted() -> bool {
	INTERRUPTED.load(Ordering::SeqCst)
}

/// While it lives, a signal ends the launch whose process group is `group` (its leader's
/// pid) instead of bb-test.
pub struct Guard(());

impl Guard {
	pub fn new(group: u32) -> Guard {
		#[cfg(unix)]
		sys::install();
		GROUP.store(group as i32, Ordering::SeqCst);
		Guard(())
	}
}

impl Drop for Guard {
	fn drop(&mut self) {
		GROUP.store(0, Ordering::SeqCst);
	}
}

/// While it lives, Ctrl-C, SIGTERM and SIGHUP never end bb-test; they only mark it
/// interrupted (and end a launch's group, if one runs): for the time a run has the
/// player's files moved, so its cleanup always runs.
pub struct Shield(());

impl Shield {
	pub fn new() -> Shield {
		#[cfg(unix)]
		sys::install();
		SHIELDED.store(true, Ordering::SeqCst);
		Shield(())
	}
}

impl Drop for Shield {
	fn drop(&mut self) {
		SHIELDED.store(false, Ordering::SeqCst);
	}
}

/// For the launch's `pre_exec`: on Linux, the child gets SIGTERM when bb-test's thread
/// that started it ends, `parent` being bb-test's pid (if bb-test is already gone, the
/// child doesn't start). Elsewhere it does nothing.
#[cfg(unix)]
pub fn die_with_parent(parent: u32) -> std::io::Result<()> {
	#[cfg(target_os = "linux")]
	{
		// SAFETY: prctl and getppid are async-signal-safe, as pre_exec requires.
		if unsafe { sys::prctl(sys::PR_SET_PDEATHSIG, sys::SIGTERM as std::ffi::c_ulong) } != 0 {
			return Err(std::io::Error::last_os_error());
		}
		if unsafe { sys::getppid() } as u32 != parent {
			return Err(std::io::Error::other("bb-test ended before the launch started"));
		}
	}
	#[cfg(not(target_os = "linux"))]
	let _ = parent;
	Ok(())
}

#[cfg(unix)]
mod sys {
	use std::ffi::c_int;
	use std::sync::Once;
	use std::sync::atomic::Ordering;

	// The same numbers on Linux and macOS.
	const SIGHUP: c_int = 1;
	const SIGINT: c_int = 2;
	const SIGKILL: c_int = 9;
	pub const SIGTERM: c_int = 15;
	const SIG_DFL: usize = 0;
	const SIG_IGN: usize = 1;
	#[cfg(target_os = "linux")]
	pub const PR_SET_PDEATHSIG: c_int = 1;

	unsafe extern "C" {
		fn signal(signum: c_int, handler: usize) -> usize;
		fn kill(pid: i32, sig: c_int) -> c_int;
		fn raise(sig: c_int) -> c_int;
		#[cfg(target_os = "linux")]
		pub fn getppid() -> i32;
		#[cfg(target_os = "linux")]
		pub fn prctl(option: c_int, ...) -> c_int;
	}

	pub fn install() {
		static ONCE: Once = Once::new();
		ONCE.call_once(|| {
			let handler: extern "C" fn(c_int) = on_signal;
			for sig in [SIGINT, SIGTERM, SIGHUP] {
				// SAFETY: the handler only uses async-signal-safe calls and atomics.
				let before = unsafe { signal(sig, handler as usize) };
				// A signal bb-test was started ignoring (nohup, a shell's background job)
				// stays ignored.
				if before == SIG_IGN {
					unsafe { signal(sig, SIG_IGN) };
				}
			}
		});
	}

	/// Ends the launch's group (the first signal politely, a second at once); with no
	/// launch running and no shield up, ends bb-test as the signal would have.
	extern "C" fn on_signal(sig: c_int) {
		let group = super::GROUP.load(Ordering::SeqCst);
		let again = super::INTERRUPTED.swap(true, Ordering::SeqCst);
		let shielded = super::SHIELDED.load(Ordering::SeqCst);
		// SAFETY: kill, signal and raise are async-signal-safe.
		unsafe {
			if group > 0 {
				kill(-group, if again { SIGKILL } else { SIGTERM });
			}
			if !shielded && (group <= 0 || again) {
				signal(sig, SIG_DFL);
				raise(sig);
			}
		}
	}

	#[cfg(test)]
	pub fn send(sig: c_int) {
		// SAFETY: raising a signal whose handler is installed.
		unsafe { raise(sig) };
	}
}

#[cfg(all(test, unix))]
mod tests {
	use super::*;
	use std::os::unix::process::{CommandExt, ExitStatusExt};
	use std::process::Command;

	#[test]
	fn a_signal_ends_the_launch_group() {
		let mut child = Command::new("sleep").arg("60").process_group(0).spawn().unwrap();
		let guard = Guard::new(child.id());
		sys::send(sys::SIGTERM);
		let status = child.wait().unwrap();
		drop(guard);
		assert_eq!(status.signal(), Some(sys::SIGTERM), "{status}");
		assert!(interrupted());
	}
}
