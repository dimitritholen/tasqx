// A headless Chrome for the scripts beside this one, driven over CDP (the DevTools
// protocol) with Node's own WebSocket and fetch: no npm dependency.
//
// Env:
//   CHROME  the browser to start (default: Google Chrome where macOS and Windows
//           install it, else google-chrome / chromium on PATH)

import { spawn, execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

// How long Chrome gets for one answer or one page load. The slowest of them takes
// a second or two; without a limit a page that never loads holds a CI job until
// the runner gives up, with Chrome still running.
const DEADLINE_MS = 30_000;

function findChrome() {
    if (process.env.CHROME) return process.env.CHROME;
    const candidates = [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "C:/Program Files/Google/Chrome/Application/chrome.exe",
        "google-chrome",
        "google-chrome-stable",
        "chromium",
        "chromium-browser",
    ];
    for (const c of candidates) {
        if (c.includes("/")) {
            if (existsSync(c)) return c;
            continue;
        }
        try {
            execFileSync("command", ["-v", c], { shell: true, stdio: "ignore" });
            return c;
        } catch {
            // try the next candidate
        }
    }
    return null;
}

async function freePort() {
    const net = await import("node:net");
    return new Promise((resolve, reject) => {
        const srv = net.createServer();
        srv.listen(0, "127.0.0.1", () => {
            const { port } = srv.address();
            srv.close(() => resolve(port));
        });
        srv.on("error", reject);
    });
}

async function waitForCdp(port, deadlineMs) {
    const until = Date.now() + deadlineMs;
    for (;;) {
        try {
            const res = await fetch(`http://127.0.0.1:${port}/json/version`, {
                signal: AbortSignal.timeout(deadlineMs),
            });
            if (res.ok) return;
        } catch {
            // Chrome not listening yet.
        }
        if (Date.now() > until) throw new Error("Chrome did not open its CDP port in time");
        await new Promise((r) => setTimeout(r, 100));
    }
}

// A minimal CDP client: one WebSocket, request ids, and an event listener
// list. That is the whole protocol surface this script needs.
class Cdp {
    constructor(ws) {
        this.ws = ws;
        this.nextId = 1;
        this.pending = new Map();
        this.listeners = new Map();
        ws.addEventListener("message", (ev) => {
            const msg = JSON.parse(ev.data);
            if (msg.id && this.pending.has(msg.id)) {
                const { resolve, reject } = this.pending.get(msg.id);
                this.pending.delete(msg.id);
                if (msg.error) reject(new Error(msg.error.message));
                else resolve(msg.result);
            } else if (msg.method) {
                const fns = this.listeners.get(msg.method);
                if (fns) fns.forEach((fn) => fn(msg.params));
            }
        });
        // Chrome dying mid-run (a crash, `--no-sandbox` getting killed) used
        // to leave every in-flight `send()` waiting on a response that would
        // never come — a silent hang instead of a failed run. Closing or
        // erroring the socket now fails every pending request so `main`'s
        // `await` chain unwinds into its `finally` cleanup instead.
        ws.addEventListener("close", () => this.fail(new Error("Chrome closed the CDP connection")));
        ws.addEventListener("error", () => this.fail(new Error("CDP websocket errored")));
    }

    static async connect(url) {
        const ws = new WebSocket(url);
        await new Promise((resolve, reject) => {
            const timer = setTimeout(() => reject(new Error("CDP websocket did not open in time")), DEADLINE_MS);
            ws.addEventListener("open", () => resolve(clearTimeout(timer)), { once: true });
            ws.addEventListener("error", () => reject(new Error("CDP websocket failed to open")), {
                once: true,
            });
        });
        return new Cdp(ws);
    }

    get isOpen() {
        return this.ws.readyState === WebSocket.OPEN;
    }

    // Rejects everything that still waits for Chrome.
    fail(err) {
        const waiting = [...this.pending.values()];
        this.pending.clear();
        for (const { reject } of waiting) reject(err);
    }

    // A promise that `start` settles through `pending`, under the key it is given.
    // Past the deadline this browser is stuck, so the connection closes too and
    // whatever is asked next fails at once.
    wait(what, key, start) {
        return new Promise((resolve, reject) => {
            const timer = setTimeout(() => {
                this.fail(new Error(`${what} took longer than ${DEADLINE_MS / 1000} s`));
                this.close();
            }, DEADLINE_MS);
            const settle = (fn) => (value) => {
                clearTimeout(timer);
                fn(value);
            };
            this.pending.set(key, { resolve: settle(resolve), reject: settle(reject) });
            start();
        });
    }

    send(method, params = {}) {
        if (!this.isOpen) {
            return Promise.reject(new Error(`CDP websocket is not open (state ${this.ws.readyState})`));
        }
        const id = this.nextId++;
        return this.wait(method, id, () => this.ws.send(JSON.stringify({ id, method, params })));
    }

    // Resolves at the next event of this name.
    next(method) {
        const key = Symbol(method);
        const fn = () => this.pending.get(key)?.resolve();
        const done = () => {
            this.pending.delete(key);
            removeListener(this, method, fn);
        };
        return this.wait(method, key, () => this.on(method, fn)).finally(done);
    }

    on(method, fn) {
        if (!this.listeners.has(method)) this.listeners.set(method, []);
        this.listeners.get(method).push(fn);
    }

    close() {
        this.ws.close();
    }
}

// Drops one listener a caller registered with `cdp.on(...)`, once it is done
// with that event — otherwise it keeps firing into a buffer nobody reads,
// and a later listener for the same method fires alongside it.
export function removeListener(cdp, method, fn) {
    const fns = cdp.listeners.get(method);
    if (fns) fns.splice(fns.indexOf(fn), 1);
}

// Starts Chrome with a profile of its own and connects to a fresh tab. The caller
// calls `close` when it is done, also after an error.
export async function launchChrome() {
    const chrome = findChrome();
    if (!chrome) throw new Error("no headless Chrome found; set CHROME to one");
    const profileDir = await mkdtemp(join(tmpdir(), "snap-web-"));
    const port = await freePort();

    const proc = spawn(
        chrome,
        [
            "--headless=new",
            `--remote-debugging-port=${port}`,
            `--user-data-dir=${profileDir}`,
            "--disable-gpu",
            "--hide-scrollbars",
            "--no-sandbox",
        ],
        { stdio: "ignore" },
    );

    let cleanedUp = false;
    const cleanup = async () => {
        if (cleanedUp) return;
        cleanedUp = true;
        // Wait for Chrome to exit before deleting its profile: it is still
        // writing there while it shuts down, and rm fails with ENOTEMPTY.
        // A Chrome that crashed has a signal and no exit code. One that does not
        // stop when asked is stopped the hard way.
        if (proc.exitCode === null && proc.signalCode === null) {
            const exited = new Promise((r) => proc.once("exit", r));
            const force = setTimeout(() => proc.kill("SIGKILL"), 5_000);
            proc.kill();
            await exited;
            clearTimeout(force);
        }
        // Its child processes let go of their files a moment later.
        await rm(profileDir, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
    };
    process.on("exit", () => {
        // Best-effort synchronous fallback; the async cleanup above already
        // ran on the success and error paths below.
        proc.kill();
    });

    try {
        await waitForCdp(port, 10_000);
        const listRes = await fetch(`http://127.0.0.1:${port}/json/new?about:blank`, {
            method: "PUT",
            signal: AbortSignal.timeout(DEADLINE_MS),
        });
        const target = await listRes.json();
        const cdp = await Cdp.connect(target.webSocketDebuggerUrl);
        const close = async () => {
            cdp.close();
            await cleanup();
        };
        return { cdp, close };
    } catch (err) {
        await cleanup();
        throw err;
    }
}

export async function navigate(cdp, url) {
    await Promise.all([cdp.next("Page.loadEventFired"), cdp.send("Page.navigate", { url })]);
}

export async function evalJs(cdp, expression, { awaitPromise = false } = {}) {
    const { result, exceptionDetails } = await cdp.send("Runtime.evaluate", {
        expression,
        returnByValue: true,
        awaitPromise,
    });
    if (exceptionDetails) {
        throw new Error(`page script failed: ${exceptionDetails.text}`);
    }
    return result.value;
}
