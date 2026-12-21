//! The search window's markup. What it finds is the document itself: the script
//! reads the pages, so there is no index to fall behind them.
//! `scripts/docs-check.mjs` searches in a browser.

/// The dialog, closed until the script opens it.
pub(super) const DIALOG: &str = "<dialog id=\"s\" aria-label=\"Search the documentation\">\
<input id=\"q\" type=\"text\" role=\"combobox\" aria-expanded=\"true\" aria-controls=\"r\" \
aria-autocomplete=\"list\" placeholder=\"A command, an option or a word\" \
aria-label=\"Search the documentation\" autocomplete=\"off\" spellcheck=\"false\">\
<ul id=\"r\" role=\"listbox\" aria-label=\"Results\"></ul>\
<div class=\"sf\"><span><kbd>\u{2191}</kbd> <kbd>\u{2193}</kbd> move</span>\
<span><kbd>Enter</kbd> open</span><span><kbd>Esc</kbd> close</span>\
<span id=\"c\" role=\"status\"></span></div></dialog>";
