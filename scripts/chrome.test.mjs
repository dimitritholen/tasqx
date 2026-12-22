// What a caller reads when Chrome does not come up: whether it ended or was
// still busy, and what it wrote to stderr. Node itself stands in for Chrome, so
// this needs no browser.
//
//   node --test scripts/chrome.test.mjs

import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { test } from "node:test";

import { follow, launchChrome, waitForCdp } from "./chrome.mjs";

// Port 1 answers nobody.
const CLOSED_PORT = 1;

function standIn(script) {
    const proc = spawn(process.execPath, ["-e", script], { stdio: ["ignore", "ignore", "pipe"] });
    return { proc, chrome: follow(proc) };
}

async function launchWith(browser) {
    const before = process.env.CHROME;
    process.env.CHROME = browser;
    try {
        return await launchChrome();
    } finally {
        if (before === undefined) delete process.env.CHROME;
        else process.env.CHROME = before;
    }
}

test("a browser that ends says so at once, with its exit code and stderr", async () => {
    const start = Date.now();
    // Node refuses Chrome's flags: exit code 9 and "bad option".
    await assert.rejects(launchWith(process.execPath), /Chrome exited with code 9 before.*bad option/s);
    assert.ok(Date.now() - start < 9_000, "it did not wait for the deadline");
});

test("a browser that cannot be started says so", async () => {
    await assert.rejects(launchWith("no/such/chrome"), /Chrome could not be started before.*ENOENT/s);
});

test("a browser that still runs at the deadline says so, with its stderr", async () => {
    const { proc, chrome } = standIn(`console.error("still loading"); setInterval(() => {}, 1000)`);
    try {
        await new Promise((r) => proc.stderr.once("data", r));
        await assert.rejects(
            waitForCdp(chrome, CLOSED_PORT, 300),
            /Chrome was still running after 0\.3 s but had not opened its CDP port.*still loading/s,
        );
    } finally {
        proc.kill();
    }
});

test("a port that takes the request and never answers ends at the deadline too", async () => {
    const { proc, chrome } = standIn("setInterval(() => {}, 1000)");
    const server = createServer(() => {});
    await new Promise((r) => server.listen(0, "127.0.0.1", r));
    try {
        const start = Date.now();
        await assert.rejects(waitForCdp(chrome, server.address().port, 300), /still running/);
        assert.ok(Date.now() - start < 2_000, "one deadline, not one for each request");
    } finally {
        server.closeAllConnections();
        server.close();
        proc.kill();
    }
});
