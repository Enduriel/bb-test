// UI snapshots for tests. ES5 only.
//
// BbTest.snapshot(root, opts) -> JSON string of the element tree under `root`
// (default document.documentElement). Each node:
//   { tag, attrs: {name: value}, text: "<own text nodes>", rect: [x, y, w, h],
//     style: {prop: value} (full computed style), children: [...] }
// opts.hidden   (default false): include subtrees whose computed display is "none"
//                (they are still listed, as { tag, attrs, hidden: true }).
// opts.styles   (default true): include computed styles.
BbTest.snapshot = function (_root, _opts)
{
	var opts = _opts || {};
	var withHidden = opts.hidden === true;
	var withStyles = opts.styles !== false;

	var walk = function (el)
	{
		var node = { tag: el.tagName.toLowerCase(), attrs: {} };
		for (var a = 0; a < el.attributes.length; a++)
			node.attrs[el.attributes[a].name] = el.attributes[a].value;

		var cs = window.getComputedStyle(el);
		if (cs && cs.display === "none" && !withHidden)
		{
			node.hidden = true;
			return node;
		}

		var text = "";
		for (var c = el.firstChild; c !== null; c = c.nextSibling)
			if (c.nodeType === 3) text += c.nodeValue;
		text = text.replace(/\s+/g, " ").replace(/^ | $/g, "");
		if (text !== "") node.text = text;

		var r = el.getBoundingClientRect();
		node.rect = [r.left, r.top, r.width, r.height];

		if (withStyles && cs)
		{
			node.style = {};
			for (var i = 0; i < cs.length; i++)
				node.style[cs[i]] = cs.getPropertyValue(cs[i]);
		}

		node.children = [];
		for (var k = 0; k < el.children.length; k++)
			node.children.push(walk(el.children[k]));
		return node;
	};

	return JSON.stringify(walk(_root || document.documentElement));
};
