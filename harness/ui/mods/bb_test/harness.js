// bb-test's harness, UI side. ES5 only: the original's UI is an old WebKit.
//
// A test's JS part sets BbTest.run = function () { ...; BbTest.done(); }. Sends go to the
// runner's local HTTP server (BbTestConfig.port, from config.js) one at a time, so they
// arrive in order and done() fires after every send has landed. Without a server (port
// 0), or once it can't be reached, they go as percent-encoded chunks through the
// Squirrel log.
var BbTest = {
	handle: null,
	run: null,
	queue: [],
	busy: false,
	useLog: !BbTestConfig.port,

	url: function () { return "http://127.0.0.1:" + BbTestConfig.port + "/"; },

	// Sends a labelled text of any size to the runner: `PROBE key = string <text>`.
	send: function (_key, _text) { this.queue.push([_key, String(_text)]); this.pump(); },

	// Has the runner screenshot the game as <shots>/<name>.png, then calls _then(null),
	// or _then(why) if it couldn't. The game keeps running meanwhile.
	shot: function (_name, _then)
	{
		if (!BbTestConfig.port)
		{
			_then("this runner takes no screenshots");
			return;
		}
		var xhr = new XMLHttpRequest();
		xhr.onreadystatechange = function ()
		{
			if (xhr.readyState === 4) _then(xhr.status === 200 ? null : (xhr.responseText || "no answer"));
		};
		xhr.open("POST", this.url() + "shot?name=" + encodeURIComponent(_name), true);
		xhr.send("");
	},

	done: function () { this.queue.push(null); this.pump(); },

	pump: function ()
	{
		if (this.busy || this.queue.length === 0) return;
		var item = this.queue.shift(), self = this;
		if (item === null) { SQ.call(this.handle, "done"); return; }
		if (this.useLog) { this.sendViaLog(item[0], item[1]); this.pump(); return; }
		this.busy = true;
		var xhr = new XMLHttpRequest(), finished = false;
		var next = function (_ok)
		{
			if (finished) return;
			finished = true;
			if (!_ok)
			{
				console.error("BbTest: the runner can't be reached, sending through the log");
				self.useLog = true;
				self.sendViaLog(item[0], item[1]);
			}
			self.busy = false;
			self.pump();
		};
		xhr.onreadystatechange = function () { if (xhr.readyState === 4) next(xhr.status === 200); };
		xhr.onerror = function () { next(false); };
		try
		{
			xhr.open("POST", this.url() + "send?key=" + encodeURIComponent(item[0]), true);
			xhr.send(item[1]);
		}
		catch (e) { next(false); }
	},

	sendViaLog: function (_key, _text)
	{
		// The game's logger cuts a message at about 3000 bytes: chunks of 2000 leave room for
		// the "PROBE_JS <key> <i> <n> " in front, as ::BbTest.out() does.
		// The key is encoded too: the reader splits the row at spaces, and the log mangles
		// markup.
		var key = encodeURIComponent(_key), enc = encodeURIComponent(_text);
		var size = 2000, n = Math.max(1, Math.ceil(enc.length / size));
		for (var i = 0; i < n; i++)
			SQ.call(this.handle, "chunk", [key, i, n, enc.substr(i * size, size)]);
	}
};
// Tests written for the earlier probe runners use this name.
var BbProbe = BbTest;

var BbTestScreen = function () {};
BbTestScreen.prototype.onConnection = function (_handle) { BbTest.handle = _handle; };
BbTestScreen.prototype.onDisconnection = function () { BbTest.handle = null; };
BbTestScreen.prototype.runTests = function ()
{
	try
	{
		BbTest.run();
	}
	catch (e)
	{
		// console.error reaches the log without the bridge.
		console.error("PROBE_FAIL (js) " + e + (e.stack ? " | " + e.stack : ""));
		BbTest.done();
	}
};
registerScreen("BbTestScreen", new BbTestScreen());
