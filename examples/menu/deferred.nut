// mode: menu
// A test that ends the run itself, after the game has run for a while.
::BbTest.DeferDone = true;
::BbTest.log("before", 1);
::Time.scheduleEvent(::TimeUnit.Real, 500, function( _ ) {
	::BbTest.log("after", 2);
	::BbTest.done();
}, null);
