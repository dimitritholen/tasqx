#!/usr/bin/env node
//
// Opens the generated guide in a browser and does what a reader does: follows an
// old link with scripts off, searches, opens a tab, uses the menu on a phone,
// reads at twice the text size, prints. The Rust tests read the markup, and
// markup can be right while the page is not (DESIGN.md D335).
//
//   node scripts/docs-check.mjs <site.html>
//
// <site.html> is what `tasqx docs --out` writes. CHROME names the browser, as for
// snap-web.mjs. Exits 1 with every check that failed.

import { resolve } from "node:path";
import { pathToFileURL } from "node:url";

import { evalJs, launchChrome, navigate } from "./chrome.mjs";

const BAR = 56;
const KEYS = { Enter: 13, Escape: 27, " ": 32 };

const [, , siteArg] = process.argv;
if (!siteArg) {
    console.error("usage: node scripts/docs-check.mjs <site.html>");
    process.exit(2);
}
const site = pathToFileURL(resolve(siteArg)).href;
const failed = [];
let cdp;

function check(what, ok, seen) {
    if (!ok) failed.push(`${what}: ${JSON.stringify(seen)}`);
}

async function open(hash, { width = 1440, height = 900, scripts = true } = {}) {
    await cdp.send("Emulation.setScriptExecutionDisabled", { value: !scripts });
    await cdp.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
    // Only the hash changes between two of these, so leave the document first.
    await navigate(cdp, "about:blank");
    await navigate(cdp, site + hash);
    await settle();
}

const settle = () => new Promise((r) => setTimeout(r, 120));
const page = (expression) => evalJs(cdp, expression);

async function press(key) {
    const code = { key, windowsVirtualKeyCode: KEYS[key], text: { Enter: "\r", " ": " " }[key] };
    await cdp.send("Input.dispatchKeyEvent", { type: "keyDown", ...code });
    await cdp.send("Input.dispatchKeyEvent", { type: "keyUp", ...code });
    await settle();
}

async function click(selector) {
    const at = await page(`(() => {
        const r = document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect();
        return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
    })()`);
    for (const type of ["mousePressed", "mouseReleased"]) {
        await cdp.send("Input.dispatchMouseEvent", { type, ...at, button: "left", clickCount: 1 });
    }
    await settle();
}

// Replaces what is in the search field, as a reader who selects and types does.
async function search(words) {
    await page(`document.querySelector("#s").open || document.querySelector(".find").click()`);
    await page(`document.querySelector("#q").select()`);
    await cdp.send("Input.insertText", { text: words });
    await settle();
    return page(`({
        ids: rows().map((li) => li.querySelector("b").textContent + " | " + li.querySelector("small").textContent),
        first: rows()[0]?.textContent ?? "",
        count: document.querySelector("#c").textContent,
    })`.replaceAll("rows()", `[...document.querySelectorAll("#r li[id]")]`));
}

const SHOWN = `[...document.querySelectorAll(".page")].filter((p) => p.checkVisibility()).map((p) => p.id)`;
const TOP = (id) => `(document.getElementById(${JSON.stringify(id)})?.getBoundingClientRect().top ?? null)`;

async function oldLinksWithoutScript() {
    // The drawing's old ids were on its `title` and `desc`, which no browser scrolls to.
    for (const id of ["arch-t", "arch-d"]) {
        await open(`#${id}`, { scripts: false });
        const seen = await page(`({ shown: ${SHOWN}, heading: ${TOP("h-how-the-pieces-fit")} })`);
        check(`#${id} leads to the drawing`, seen.shown.join() === "api" && seen.heading >= BAR && seen.heading < 400, seen);
    }
    const row = `getComputedStyle(document.querySelector('.navrow[href="#wiki-dates-reminders-and-recurrence"]'))`;
    for (const id of ["h-recurrence", "wiki-dates-reminders-and-recurrence-tbl0-h0"]) {
        await open(`#${id}`, { scripts: false });
        const seen = await page(`({ shown: ${SHOWN}, top: ${TOP(id)}, weight: ${row}.fontWeight })`);
        check(`#${id} shows its page`, seen.shown.join() === "wiki-dates-reminders-and-recurrence", seen);
        check(`#${id} is on screen, below the bar`, seen.top >= BAR && seen.top < 400, seen);
        check(`#${id} marks its row in the sidebar`, seen.weight === "600", seen);
    }
}

async function searchFinds() {
    await open("");
    for (const [words, wanted] of [
        ["recurring", "Recurrence | Dates, reminders and recurrence"],
        ["snooze", "--wait | tasqx add"],
        ["due", "--due | tasqx add"],
        ["done", "tasqx done | Commands"],
        ["tasqx_work", "tasqx_work | The MCP server"],
        ["task.add", "task.add | The JSON API"],
    ]) {
        const { ids } = await search(words);
        check(`"${words}" finds "${wanted}"`, ids.slice(0, 10).includes(wanted), ids.slice(0, 10));
        check(`"${words}" gives no two results that read the same`, new Set(ids).size === ids.length, ids);
    }
    const { count } = await search("due");
    check("a list that is cut off says so", /^40 of \d+ results$/.test(count), count);
}

// Every object has a `constructor`; the search once took it for a list of words
// and left the results of the query before it.
async function searchForgetsTheLastQuery() {
    await open("");
    await search("due");
    const seen = await search("constructor");
    check(`"constructor" does not keep the results for "due"`, !seen.first.includes("--due"), seen);
    await search("zebra constructor");
    await press("Enter");
    check("Enter opens nothing when nothing is found", (await page("location.hash")) === "", await page("location.hash"));
}

async function searchOpensTheTab() {
    await cdp.send("Emulation.setUserAgentOverride", { userAgent: "Mozilla/5.0 (X11; Linux x86_64)" });
    await open("");
    const { first } = await search("scoop");
    await press("Enter");
    const state = `({ hash: location.hash, top: ${TOP("h-scoop")},
        panel: document.getElementById("h-scoop-panel").checkVisibility() })`;
    const found = await page(state);
    check(`"scoop" leads to its tab`, first.includes("Scoop") && found.hash === "#h-scoop", { first, ...found });
    check("the tab a result is in opens", found.panel, found);
    check("and is below the bar", found.top >= BAR, found);
    await open("#h-scoop");
    const linked = await page(state);
    check("a link to a tab opens it below the bar", linked.panel && linked.top >= BAR, linked);
}

async function phoneMenu() {
    // Open and in sight: the reader is halfway down a page.
    const open_ = `(() => {
        const nav = document.querySelector("#nav");
        return nav.checkVisibility() && nav.contains(document.elementFromPoint(150, 120));
    })()`;
    const old = "#wiki-first-tasks--getting-help";
    await open(old, { width: 390, height: 844, scripts: false });
    for (const wanted of [true, false]) {
        await click(".menu summary");
        const seen = await page(`({ open: ${open_}, hash: location.hash, shown: ${SHOWN} })`);
        const kept = seen.hash === old && seen.shown.join() === "wiki-first-tasks";
        check(`without a script the menu ${wanted ? "opens" : "closes"} and the page stays`, seen.open === wanted && kept, seen);
    }
    await open(old, { width: 390, height: 844 });
    await page(`document.querySelector(".menu summary").focus()`);
    for (const wanted of [true, false]) {
        await press(" ");
        check(`Space ${wanted ? "opens" : "closes"} the menu`, (await page(open_)) === wanted, wanted);
    }
}

// Twice the text size on a phone: no page may be wider than the screen.
async function largeText() {
    await cdp.send("Page.setFontSizes", { fontSizes: { standard: 32, fixed: 26 } });
    await open("", { width: 390, height: 844 });
    const size = await page(`getComputedStyle(document.documentElement).fontSize`);
    check("the text is twice as large", size === "32px", size);
    const wide = await page(`(() => {
        const wide = [];
        for (const { id } of document.querySelectorAll(".page")) {
            location.hash = id;
            const width = document.documentElement.scrollWidth;
            if (width > innerWidth) wide.push(id + " " + width);
        }
        return wide;
    })()`);
    check("no page is wider than a phone at 200% text", wide.length === 0, wide);
    await cdp.send("Page.setFontSizes", { fontSizes: { standard: 16, fixed: 13 } });
}

async function print() {
    await open("#filters", { width: 794, height: 1123 });
    const dark = [{ name: "prefers-color-scheme", value: "dark" }];
    await cdp.send("Emulation.setEmulatedMedia", { media: "print", features: dark });
    const cut = `[...document.querySelectorAll(".page pre, .page .arch")].filter((e) => e.checkVisibility()
        && (e.scrollWidth > e.clientWidth + 1 || e.scrollHeight > e.clientHeight + 1)).length`;
    const seen = await page(`({ cut: ${cut}, controls: [".skip", ".bar", "#nav", ".pn"]
        .filter((s) => [...document.querySelectorAll(s)].some((e) => e.checkVisibility())) })`);
    check("a printed page is whole and has no controls", seen.cut === 0 && !seen.controls.length, seen);
    const ink = await page(`getComputedStyle(document.body).color.match(/\\d+/g).map(Number)`);
    check("paper gets dark text, also from a dark screen", Math.max(...ink.slice(0, 3)) < 100, ink);
    await page(`location.hash = "overview"`);
    const twice = await page(`[...document.querySelectorAll("#overview .slim")].filter((e) => e.checkVisibility()).length`);
    check("a screen is printed once", twice === 0, twice);
    const tabs = `[...document.querySelectorAll("#overview [role=tabpanel]")]`;
    check("every tab is printed", await page(`${tabs}.length > 0 && ${tabs}.every((e) => e.checkVisibility())`), 0);
    await cdp.send("Emulation.setEmulatedMedia", { media: "", features: [] });
}

// The home page's session: typed once on arrival, all there at once without the
// script or for a reader who asked for less motion, and stopped or replayed from
// the keyboard, while nothing on the page moves out of its place.
const STEPS = `[...document.querySelectorAll("#overview .session li")]`;
const SESSION = `({
    playing: document.querySelector("#overview .session").classList.contains("play"),
    hidden: ${STEPS}.filter((li) => [li, ...li.querySelectorAll("p, .out, .ln")].some((e) =>
        getComputedStyle(e).opacity !== "1" || e.scrollWidth > e.clientWidth + 1 && e.matches(".ln"))).length,
    steps: ${STEPS}.length,
    button: document.querySelector("#overview .session button.replay")?.textContent ?? null,
    height: document.querySelector("#overview .session").getBoundingClientRect().height,
})`;

async function sessionPlays() {
    await open("", { scripts: false });
    const bare = await page(SESSION);
    check("without a script the session is all there", bare.steps === 4 && bare.hidden === 0 && !bare.playing, bare);

    await cdp.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
    await open("");
    const still = await page(SESSION);
    check("with less motion the session is all there at once", still.hidden === 0 && !still.playing && still.button === "Replay", still);
    await page(`document.querySelector("#overview .session button.replay").focus()`);
    await press("Enter");
    const replayed = await page(SESSION);
    check("Enter on Replay plays it again", replayed.playing && replayed.button === "Skip", replayed);
    await press("Enter");
    const skipped = await page(SESSION);
    check("Enter on Skip shows it all", !skipped.playing && skipped.hidden === 0 && skipped.button === "Replay", skipped);
    await cdp.send("Emulation.setEmulatedMedia", { features: [] });

    await open("");
    await page(`window.shifted = 0; new PerformanceObserver((list) => { for (const e of list.getEntries())
        if (!e.hadRecentInput) window.shifted += e.value; }).observe({ type: "layout-shift" })`);
    const playing = await page(SESSION);
    await new Promise((r) => setTimeout(r, 2500));
    const later = await page(`({ ...${SESSION}, shifted: window.shifted })`);
    check("on arrival the session plays", playing.playing && playing.hidden > 0 && playing.button === "Skip", playing);
    check("nothing moves while it plays", later.shifted < 0.001 && later.height === playing.height, { playing, later });
    await page(`document.querySelector("#overview .session button.replay").focus()`);
    await press("Enter");
    const done = await page(SESSION);
    check("Skip shows it all at its own height", !done.playing && done.hidden === 0 && done.height === playing.height, done);
}

const CHECKS = [oldLinksWithoutScript, searchFinds, searchForgetsTheLastQuery, searchOpensTheTab, sessionPlays, phoneMenu, largeText, print];

async function main() {
    const chrome = await launchChrome();
    cdp = chrome.cdp;
    try {
        await cdp.send("Page.enable");
        await cdp.send("Runtime.enable");
        cdp.on("Runtime.exceptionThrown", ({ exceptionDetails: e }) =>
            failed.push(`the page's script failed: ${(e.exception?.description ?? e.text).split("\n")[0]}`));
        for (const run of CHECKS) {
            await run().catch((err) => failed.push(`${run.name}: ${err.message}`));
            if (!cdp.isOpen) break;
        }
    } finally {
        await chrome.close();
    }
    if (failed.length) throw new Error(`the guide is broken for a reader:\n  ${failed.join("\n  ")}`);
    // The start time is what the deadline in chrome.mjs has to cover on a CI runner.
    const ready = (chrome.readyMs / 1000).toFixed(1);
    console.log(`docs-check: ${CHECKS.length} checks passed; Chrome was ready after ${ready} s`);
}

main().catch((err) => {
    console.error(`docs-check.mjs: ${err.message}`);
    process.exit(1);
});
