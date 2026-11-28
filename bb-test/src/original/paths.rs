//! Where the original game (Steam's Windows build under Proton) keeps what a run touches.
//! The names of the run's own files and folders are the earlier probe runner's
//! (`run_probe.py`), so that each recovers what the other left.

use std::path::{Path, PathBuf};

/// The game's executable, and how its processes are recognized.
pub const GAME_EXE: &str = "BattleBrothers.exe";
/// The file in the saves' snapshot that says when it was taken.
pub const SAVES_STAMP: &str = ".bb_probe_snapshot";

pub struct Paths {
	/// The game's folder (`.../steamapps/common/Battle Brothers`).
	pub game: PathBuf,
	/// Its `data` folder.
	pub data: PathBuf,
	/// The installed mods a run holds aside, beside `data/` (renames: the same filesystem).
	pub held_mods: PathBuf,
	/// The mods a run copies into `data/` (`[{name, sha256}]`), each recorded before it lands.
	pub with_mods_state: PathBuf,
	/// The earlier runner's loose files under the game folder (`{files, dirs}`): bb-test
	/// places none, but removes an interrupted run's.
	pub with_loose_state: PathBuf,
	/// The game's Proton prefix data (`.../steamapps/compatdata/365360`).
	pub compat: PathBuf,
	/// Steam's own folder.
	pub steam: PathBuf,
	/// The game's folder in the prefix's documents: its log, settings and saves.
	pub documents: PathBuf,
	pub log: PathBuf,
	/// The player's settings (a binary file): put back byte for byte after every run.
	pub config: PathBuf,
	pub config_backup: PathBuf,
	/// The copy for `config_backup` as it's made, renamed to it once whole.
	pub config_backup_partial: PathBuf,
	/// The player's saves and the mods' settings storages.
	pub saves: PathBuf,
	/// The snapshot of `saves` a run with mods takes, and when it took it. The stamp is
	/// written last, so a snapshot without one is incomplete (an older bb-test, or the
	/// earlier runner, copied straight into `saves_backup`).
	pub saves_backup: PathBuf,
	pub saves_stamp: PathBuf,
	/// The snapshot as it's taken, stamp included, renamed to `saves_backup` once whole.
	pub saves_backup_partial: PathBuf,
	/// The mods' settings storages a run holds aside, and their records.
	pub held_settings: PathBuf,
	pub held_settings_state: PathBuf,
}

impl Paths {
	/// The paths of the install whose data folder is `data`, run by the Steam in `steam`.
	/// Fails unless the game is Steam's, with a Proton prefix beside it.
	pub fn new(data: &Path, steam: &Path) -> Result<Paths, String> {
		let data = data.to_path_buf();
		let game = data.parent().ok_or_else(|| format!("{}: no game folder above it", data.display()))?.to_path_buf();
		// <library>/steamapps/common/<game>: the prefix is <library>/steamapps/compatdata/<app>.
		let steamapps = game.parent().and_then(Path::parent).filter(|p| p.file_name().is_some_and(|n| n == "steamapps"));
		let compat = steamapps
			.map(|s| s.join("compatdata").join(bb_test_core::install::steam::APP_ID.to_string()))
			.filter(|c| c.join("pfx").is_dir())
			.ok_or_else(|| {
				format!(
					"{} isn't a Steam install with a Proton prefix beside it (steamapps/compatdata/{}): the original runs on Linux through Steam's Proton. Run the game once from Steam first.",
					game.display(),
					bb_test_core::install::steam::APP_ID
				)
			})?;
		let documents = compat.join("pfx/drive_c/users/steamuser/Documents/Battle Brothers");
		Ok(Paths {
			held_mods: game.join(bb_test_core::mods_aside::HELD_MODS),
			with_mods_state: game.join(bb_test_core::mods_aside::WITH_MODS_STATE),
			with_loose_state: game.join("_bb_probe_with_loose.json"),
			log: documents.join("log.html"),
			config: documents.join("config.cfg"),
			config_backup: documents.join("config.cfg.bb_probe_backup"),
			config_backup_partial: documents.join("config.cfg.bb_probe_backup.partial"),
			saves: documents.join("savegames"),
			saves_backup: documents.join("savegames.bb_probe_backup"),
			saves_stamp: documents.join("savegames.bb_probe_backup").join(SAVES_STAMP),
			saves_backup_partial: documents.join("savegames.bb_probe_backup.partial"),
			held_settings: documents.join("_bb_probe_held_settings"),
			held_settings_state: documents.join("_bb_probe_held_settings.json"),
			steam: steam.to_path_buf(),
			documents,
			compat,
			data,
			game,
		})
	}

	/// The prefix Wine runs the game in.
	pub fn prefix(&self) -> PathBuf {
		self.compat.join("pfx")
	}

	/// The Proton build Steam last ran the game with: `config_info`'s second line is
	/// `<proton>/files/share/fonts/`.
	pub fn proton(&self) -> Result<PathBuf, String> {
		let info = self.compat.join("config_info");
		let text = std::fs::read_to_string(&info).map_err(|e| format!("{}: {e} (run the game once from Steam)", info.display()))?;
		let fonts = text.lines().nth(1).map(|l| Path::new(l.trim_end_matches('/'))).ok_or_else(|| format!("{}: no Proton named", info.display()))?;
		// .../files/share/fonts -> ...
		let proton = fonts.ancestors().nth(3).map(|root| root.join("proton"));
		proton.filter(|p| p.is_file()).ok_or_else(|| format!("{}: the Proton it names ({}) isn't there", info.display(), fonts.display()))
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_steam_install_and_its_prefix() {
		let root = std::env::temp_dir().join(format!("bb-test-paths-{}", std::process::id()));
		let _ = std::fs::remove_dir_all(&root);
		let library = root.join("library/steamapps");
		let data = library.join("common/Battle Brothers/data");
		std::fs::create_dir_all(&data).unwrap();
		assert!(Paths::new(&data, &root).is_err(), "no prefix yet");
		let compat = library.join("compatdata/365360");
		std::fs::create_dir_all(compat.join("pfx")).unwrap();
		let proton = root.join("Proton 9.0/files/share/fonts");
		std::fs::create_dir_all(&proton).unwrap();
		std::fs::write(root.join("Proton 9.0/proton"), "").unwrap();
		std::fs::write(compat.join("config_info"), format!("9.0-1\n{}/\n", proton.display())).unwrap();
		let paths = Paths::new(&data, &root).unwrap();
		assert_eq!(paths.held_mods, library.join("common/Battle Brothers/_bb_probe_held_mods"));
		assert_eq!(paths.log, compat.join("pfx/drive_c/users/steamuser/Documents/Battle Brothers/log.html"));
		assert_eq!(paths.proton().unwrap(), root.join("Proton 9.0/proton"));
		std::fs::remove_dir_all(&root).unwrap();
	}
}
