// bb-test's harness. The runner mounts it as the last mod of a run, with that run's
// bb_test/config.nut and the tests (bb_test/tests.nut, and bb_test/setup.nut,
// bb_test/preload.nut, ui/mods/bb_test/tests.js when the run has them). It is never
// installed for play. See docs/format.md for what tests can use.
::BbTest <- {
	// Set by bb_test/config.nut.
	Mode = "menu",
	Seed = "bb-test",
	Mods = [],
	HasTests = false,
	HasSetup = false,
	HasPreload = false,
	HasJS = false,

	Ran = false,
	CampaignStarted = false,

	// A test that watches the game over time sets this, keeps working from scheduled
	// events and ends the run with done().
	DeferDone = false,

	function run()
	{
		if (this.Ran) return;
		this.Ran = true;
		::logInfo("PROBE_BEGIN mode=" + this.Mode);
		foreach (id in this.Mods)
		{
			if (!::Hooks.hasMod(id)) ::logInfo("PROBE_MISSING_MOD " + id);
		}
		if (this.HasTests)
		{
			try
			{
				::include("bb_test/tests");
			}
			catch (e)
			{
				::logError("PROBE_FAIL " + e);
			}
		}
		if (this.HasJS)
		{
			// The JS part reports back through this bridge and ends the run.
			this.UI.JSHandle = ::UI.connect("BbTestScreen", this.UI);
			this.UI.JSHandle.asyncCall("runTests", null);
		}
		else if (!this.DeferDone)
		{
			this.done();
		}
	}

	function done()
	{
		::logInfo("PROBE_DONE");
	}

	// "<type> <value>", as every PROBE line's value is written.
	function typed( _value )
	{
		return typeof _value + " " + _value;
	}

	// Logs `PROBE key = <type> <value>`.
	function log( _key, _value )
	{
		::logInfo("PROBE " + _key + " = " + this.typed(_value));
	}

	// Logs what _f returns, or the error it throws as a string "ERROR <error>".
	function p( _key, _f )
	{
		local v;
		try { v = _f(); } catch (e) { v = "ERROR " + e; }
		this.log(_key, v);
	}

	// As p(), and the test fails unless the value has _expected's type and value.
	function check( _key, _f, _expected )
	{
		local v;
		try { v = _f(); } catch (e) { v = "ERROR " + e; }
		this.log(_key, v);
		if (typeof v != typeof _expected || v != _expected)
		{
			::logInfo("PROBE_CHECK_FAIL " + _key + " = " + this.typed(v) + ", expected " + this.typed(_expected));
		}
	}

	// The game's logger cuts a message at about 3000 bytes and drops much longer ones.
	// out() logs a string of any length: short as one PROBE line, long as PROBE_PART rows
	// the runner puts back together. The key must not contain spaces.
	function out( _key, _text )
	{
		local s = "" + _text, size = 2000;
		if (s.len() <= size)
		{
			this.log(_key, s);
			return;
		}
		// Parts end at a character's start, never inside a UTF-8 sequence: a cut one would
		// reach the log as two broken characters. `& 0xC0` reads a byte whether indexing
		// gives it signed or not; continuation bytes are 0x80-0xBF.
		local parts = [], start = 0;
		while (start < s.len())
		{
			local end = start + size;
			if (end >= s.len()) end = s.len();
			else
			{
				local cut = end;
				while (cut > start && (s[cut] & 0xC0) == 0x80) cut--;
				if (cut > start) end = cut;
			}
			parts.push(s.slice(start, end));
			start = end;
		}
		foreach (i, part in parts)
			::logInfo("PROBE_PART " + _key + " " + i + " " + parts.len() + " " + part);
	}

	// The JS side's bridge: BbTest.send() in harness.js streams percent-encoded chunks
	// here when it can't reach the runner directly.
	UI = {
		JSHandle = null,
		function chunk( _d ) { ::logInfo("PROBE_JS " + _d[0] + " " + _d[1] + " " + _d[2] + " " + _d[3]); },
		function done() { ::BbTest.done(); }
	}
};
// Tests written for the earlier probe runners use this name.
::BbProbe <- ::BbTest;

::include("bb_test/config");

if (::BbTest.HasJS)
{
	::Hooks.registerJS("ui/mods/bb_test/config.js");
	::Hooks.registerJS("ui/mods/bb_test/harness.js");
	::Hooks.registerJS("ui/mods/bb_test/snapshot.js");
	::Hooks.registerJS("ui/mods/bb_test/tests.js");
}

local mod = ::Hooks.register("mod_bb_test", "0.1.0", "bb-test harness");
::BbTest.Mod <- mod;
if (::BbTest.HasPreload)
{
	// Runs now, in the harness's preload: hooks, early instrumentation.
	try { ::include("bb_test/preload"); }
	catch (e) { ::logError("PROBE_FAIL (preload) " + e); }
}
mod.queue(function() {
	mod.hook("scripts/states/main_menu_state", function(q) {
		q.onShow = @(__original) function() {
			__original();
			if (::BbTest.Mode == "menu")
			{
				::BbTest.run();
			}
			else if (!::BbTest.CampaignStarted)
			{
				::BbTest.CampaignStarted = true;
				if (::BbTest.HasSetup)
				{
					// Runs before the campaign starts, e.g. to set a mod's settings.
					try { ::include("bb_test/setup"); }
					catch (e) { ::logError("PROBE_FAIL (setup) " + e); }
				}
				// MSU first shows its new-campaign settings screen while any mod registers
				// such settings, and starts only on that screen's Save. Nobody presses it
				// here: mark it confirmed, so the campaign starts with the settings as they are.
				if ("ModSettingsShown" in this.m) this.m.ModSettingsShown = true;
				// A campaign's scripts report achievements as they play. A test run is not
				// the player's doing, so nothing of it may reach their account.
				::updateAchievement <- function( ... ) {};
				::logInfo("PROBE_CAMPAIGN_START seed=" + ::BbTest.Seed);
				// The settings table new_campaign_menu_module.parseSettingsFromJS builds. The
				// name is the earlier runners', which recorded outputs show in places.
				this.campaign_menu_module_onStartPressed({
					Name = "Probe Company",
					Banner = ::Const.PlayerBanners[0],
					Difficulty = 1,
					EconomicDifficulty = 1,
					BudgetDifficulty = 1,
					Ironman = false,
					ExplorationMode = false,
					GreaterEvil = ::Const.World.GreaterEvilType.Random,
					PermanentDestruction = false,
					Seed = ::BbTest.Seed,
					StartingScenario = "scenario.early_access"
				});
			}
		}
	});
	mod.hook("scripts/states/world_state", function(q) {
		// init() runs startNewCampaign(); tests run after it, on the set-up world.
		q.init = @(__original) function() {
			// Never autosave: it would overwrite the player's autosave.sav.
			this.m.IsAutosaving = false;
			__original();
			this.m.IsAutosaving = false;
			if (::BbTest.Mode == "campaign")
				::BbTest.run();
		}
	});
});
