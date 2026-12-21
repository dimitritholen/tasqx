#!/usr/bin/env node
//
// Rasterise the WHOLE generated docs site, page by page, at two widths and
// two themes, so a product-owner pass can judge it as images rather than by
// opening every hash route by hand (docs/maintainers/terminal-style.md §14).
//
//   node scripts/snap-web.mjs <site.html> [out-dir] [anchor,anchor,…]
//
//   node scripts/snap-web.mjs target/site.html target/snaps/site
//   node scripts/snap-web.mjs target/site.html target/snaps/site api-task.done,obj-task-fields
//
// With the third argument, ONLY those in-page ids are shot — the part of a
// long page the 4-viewport cap on full shots never reaches. Each is opened by
// hash (the site reveals its page and scrolls it into view) and clipped from
// the element's top, capped at 3 viewport heights:
//   anchor-<id>-<width>-<theme>.png   (no report.json on an anchor run)
//
// Env:
//   CHROME  headless browser (default: the macOS Google Chrome.app, else
//           google-chrome / chromium on PATH)
//
// <site.html> is `tasqx docs --stdout` (or `--out`) redirected to a file — see
// docs/maintainers/terminal-style.md §14 for the dev-build command line.
//
// Why CDP (Chrome DevTools Protocol) and not `--window-size`: headless Chrome
// on macOS floors `--window-size` at 500px, so asking for a 390px-wide mobile
// screenshot that way silently gives back a 500px layout cropped to 390 — the
// wrong picture with no error. Driving Chrome over CDP's
// Emulation.setDeviceMetricsOverride instead sets the *viewport* Chrome lays
// pixels out against, which has no such floor. This script starts Chrome
// itself with remote debugging on, talks to it with Node's built-in
// WebSocket and fetch (no npm dependencies), and tears it down on exit.
//
// Output (all under `out-dir`, gitignored via target/):
//   <page>-<width>-<theme>.png        first viewport
//   <page>-<width>-<theme>-full.png   full page, capped at 4 viewport heights
//   report.json                       overflow + console diagnostics, once
//                                      per page/width (theme-independent)

import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

import { evalJs, launchChrome, navigate, removeListener } from "./chrome.mjs";

const [, , siteArg, outArg, anchorArg] = process.argv;
if (!siteArg) {
    console.error("usage: node scripts/snap-web.mjs <site.html> [out-dir]");
    process.exit(2);
}
const sitePath = resolve(siteArg);
const outDir = resolve(outArg || "target/snaps/site");
const anchors = anchorArg ? anchorArg.split(",").filter(Boolean) : [];

const WIDTHS = [
    { width: 1400, height: 900 },
    { width: 390, height: 844 },
];
const THEMES = ["light", "dark"];
const MAX_VIEWPORTS = 4;
// Waits for the page a hash change shows to be laid out and painted, before
// touching emulation, diagnostics or the screenshot itself.
async function settle() {
    await new Promise((r) => setTimeout(r, 100));
}

async function main() {
    await mkdir(outDir, { recursive: true });
    const { cdp, close } = await launchChrome();
    try {
        await cdp.send("Page.enable");
        await cdp.send("Runtime.enable");

        // Listening only starts once the per-page loop below does, so an
        // error thrown while the site's own script first runs — before any
        // page is ever hashed to — was silently dropped. Registering here,
        // before `navigate`, catches those; they land in `report.json` as a
        // `phase: "startup"` entry rather than nowhere.
        const startupErrors = [];
        const onStartupConsole = (p) => {
            if (p.type === "error") {
                startupErrors.push(p.args.map((a) => a.value ?? a.description ?? "").join(" "));
            }
        };
        const onStartupException = (p) => {
            startupErrors.push(p.exceptionDetails.text + ": " + (p.exceptionDetails.exception?.description ?? ""));
        };
        cdp.on("Runtime.consoleAPICalled", onStartupConsole);
        cdp.on("Runtime.exceptionThrown", onStartupException);

        // The site is one HTML file: every `.page` section is already in the
        // DOM, and a click on a nav link (or setting `location.hash`) changes
        // which one is visible (the stylesheet's `:target`). So this loads
        // the file exactly once and then switches pages the same way a reader
        // does — by changing the hash — never re-navigating Chrome, which
        // would not even fire a fresh `Page.loadEventFired` for a same-document
        // hash change.
        const fileUrl = pathToFileURL(sitePath).href;
        await navigate(cdp, fileUrl);

        // Page ids come from the site itself — `<section class="page" id="…">`
        // is what crates/tasqx-cli/src/docs/chrome.rs emits for every page
        // — so a new page in the site is picked up with no change here.
        if (anchors.length) {
            await shootAnchors(cdp);
            return;
        }

        const pageIds = await evalJs(
            cdp,
            `Array.prototype.slice.call(document.querySelectorAll('.page')).map(function (p) { return p.id; })`,
        );
        if (pageIds.length === 0) {
            console.error(`snap-web.mjs: no .page sections found in ${sitePath} — is it a generated site?`);
            process.exit(1);
        }

        // Startup listening ends here; each page below collects into its own
        // buffer instead (finding: errors must not bleed across pages).
        removeListener(cdp, "Runtime.consoleAPICalled", onStartupConsole);
        removeListener(cdp, "Runtime.exceptionThrown", onStartupException);

        const report = [
            { page: null, width: null, phase: "startup", consoleErrors: startupErrors },
        ];
        for (const pageId of pageIds) {
            const consoleErrors = [];
            const onConsole = (p) => {
                if (p.type === "error") {
                    consoleErrors.push(p.args.map((a) => a.value ?? a.description ?? "").join(" "));
                }
            };
            const onException = (p) => {
                consoleErrors.push(p.exceptionDetails.text + ": " + (p.exceptionDetails.exception?.description ?? ""));
            };
            cdp.on("Runtime.consoleAPICalled", onConsole);
            cdp.on("Runtime.exceptionThrown", onException);

            await gotoHash(cdp, pageId);
            await settle();

            for (const { width, height } of WIDTHS) {
                // Reset per viewport: an error is only ever reported under
                // the width that actually produced it, not copied onto
                // every width after (finding: errors copied across widths).
                consoleErrors.length = 0;
                await cdp.send("Emulation.setDeviceMetricsOverride", {
                    width,
                    height,
                    deviceScaleFactor: 1,
                    mobile: width < 600,
                });
                await evalJs(cdp, `window.scrollTo(0, 0)`);

                const diag = await evalJs(
                    cdp,
                    overflowDiagnosticJs(),
                );

                for (const theme of THEMES) {
                    await setTheme(cdp, theme);
                    const base = `${pageId}-${width}-${theme}`;
                    await screenshot(cdp, join(outDir, `${base}.png`), null);
                    const fullHeight = Math.min(diag.pageScrollHeight, height * MAX_VIEWPORTS);
                    await screenshot(cdp, join(outDir, `${base}-full.png`), {
                        x: 0,
                        y: 0,
                        width,
                        height: fullHeight,
                        scale: 1,
                    });
                }

                report.push({
                    page: pageId,
                    width,
                    pageScrollOverflow: diag.pageScrollOverflow,
                    offenders: diag.offenders,
                    consoleErrors: consoleErrors.slice(),
                });
            }

            removeListener(cdp, "Runtime.consoleAPICalled", onConsole);
            removeListener(cdp, "Runtime.exceptionThrown", onException);
        }

        await writeFile(join(outDir, "report.json"), JSON.stringify(report, null, 2));
        console.log(`wrote ${pageIds.length} pages to ${outDir}`);

    } finally {
        await close();
    }
}

async function shootAnchors(cdp) {
    for (const id of anchors) {
        await gotoHash(cdp, id);
        await settle();
        for (const { width, height } of WIDTHS) {
            await cdp.send("Emulation.setDeviceMetricsOverride", {
                width,
                height,
                deviceScaleFactor: 1,
                mobile: width < 600,
            });
            const box = await evalJs(
                cdp,
                `(function () {
                   var el = document.getElementById(${JSON.stringify(id)});
                   if (!el) { return null; }
                   el.scrollIntoView();
                   var r = el.getBoundingClientRect();
                   return { y: r.top + window.scrollY, h: r.height };
                 }())`,
            );
            if (!box) throw new Error(`no element with id ${id}`);
            for (const theme of THEMES) {
                await setTheme(cdp, theme);
                await screenshot(cdp, join(outDir, `anchor-${id}-${width}-${theme}.png`), {
                    x: 0,
                    y: box.y,
                    width,
                    height: Math.max(1, Math.min(box.h, height * 3)),
                    scale: 1,
                });
            }
        }
    }
    console.log(`wrote ${anchors.length} anchors to ${outDir}`);
}

function overflowDiagnosticJs() {
    return `(function () {
      function overflows(el) {
        for (var n = el.parentElement; n; n = n.parentElement) {
          var cs = getComputedStyle(n);
          if (cs.overflowX === 'auto' || cs.overflowX === 'scroll') { return null; }
        }
        var r = el.getBoundingClientRect();
        if (r.right > window.innerWidth + 1) { return r; }
        return null;
      }
      var offenders = [];
      Array.prototype.slice.call(document.querySelectorAll('*')).forEach(function (el) {
        var r = overflows(el);
        if (r) {
          offenders.push({
            tag: el.tagName.toLowerCase(),
            class: el.className && el.className.toString ? el.className.toString() : '',
            id: el.id || '',
            right: Math.round(r.right),
          });
        }
      });
      return {
        pageScrollOverflow: document.documentElement.scrollWidth > window.innerWidth,
        pageScrollHeight: document.documentElement.scrollHeight,
        offenders: offenders,
      };
    }())`;
}

// Switches the visible page the same way a reader clicking a nav link does:
// set `location.hash`, which the site's stylesheet answers through `:target`.
// No `Page.navigate` here —
// a same-document hash change does not fire `Page.loadEventFired` again, so
// waiting on that event would hang.
async function gotoHash(cdp, id) {
    await evalJs(
        cdp,
        `new Promise(function (resolve) {
           if (location.hash.slice(1) === ${JSON.stringify(id)}) { resolve(); return; }
           window.addEventListener('hashchange', function once() {
             window.removeEventListener('hashchange', once);
             resolve();
           });
           location.hash = ${JSON.stringify(id)};
           setTimeout(resolve, 300);
         })`,
        { awaitPromise: true },
    );
}

// Forces the theme the way a reader's system does: the site follows
// `prefers-color-scheme` and nothing else (crates/tasqx-cli/src/docs/style.rs::css),
// so the media feature is emulated rather than any attribute set.
async function setTheme(cdp, mode) {
    await cdp.send("Emulation.setEmulatedMedia", {
        features: [{ name: "prefers-color-scheme", value: mode }],
    });
}

async function screenshot(cdp, path, clip) {
    const params = { format: "png" };
    if (clip) {
        params.clip = clip;
        params.captureBeyondViewport = true;
    }
    const { data } = await cdp.send("Page.captureScreenshot", params);
    await writeFile(path, Buffer.from(data, "base64"));
}

main().catch((err) => {
    console.error(`snap-web.mjs: ${err.message}`);
    process.exit(1);
});
