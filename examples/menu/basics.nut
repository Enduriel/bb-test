// mode: menu
// What a test looks like: values logged with their types, one checked in place.
local t = ::BbTest;
t.p("floor", @() ::Math.floor(2.5));
t.p("round", @() ::Math.round(2.5));
t.p("missing global", @() ::NoSuchGlobal);
t.check("hooks loaded", @() ::Hooks.hasMod("mod_modern_hooks"), true);
local long = "";
for (local i = 0; i < 300; i++)
	long += "0123456789";
t.out("long", long);
