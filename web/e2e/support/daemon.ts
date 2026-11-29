import { type ChildProcess, spawn } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";

import { type FullConfig, request } from "@playwright/test";

import { session } from "./session";

/** How long a daemon may take to start, far past what it takes on a busy machine */
const STARTUP_MS = 120_000;
/** How long it has to stop before it is killed */
const STOP_MS = 10_000;

/**
 * Starts a daemon for each worker through serve.sh, each on a port it picks itself, waits until
 * they say they have started, and logs each in with the built-in account. Puts their ports in
 * E2E_PORTS and the directory of their session cookies in E2E_SESSIONS, where the workers, which
 * load the config again after this, find them. Gives back what stops them
 */
export default async function startDaemons(config: FullConfig): Promise<() => Promise<void>> {
  const sessions = await mkdtemp(join(tmpdir(), "reseek-e2e-"));
  process.env.E2E_SESSIONS = sessions;
  const serves: ChildProcess[] = [];
  const stopAll = async () => {
    await Promise.all(serves.map(stop));
    await rm(sessions, { recursive: true, force: true });
  };
  try {
    const ports = await Promise.all(
      Array.from({ length: config.workers }, async (_, index) => {
        const serve = spawn(fileURLToPath(new URL("./serve.sh", import.meta.url)), {
          env: { ...process.env, E2E_PORT: "0" },
          // its own process group, which a Ctrl-C at the terminal does not reach and the last
          // resort of a stop kills whole
          detached: true,
          // serve.sh stops the daemon once its standard input ends, which the runner's exit ends
          // too
          stdio: ["pipe", "pipe", "inherit"]
        });
        serves.push(serve);
        const port = await started(serve);
        await logIn(port, index);
        return port;
      })
    );
    process.env.E2E_PORTS = ports.join(",");
    process.stderr.write(`the daemons for the browser tests listen on ports ${ports.join(", ")}\n`);
  } catch (error) {
    await stopAll();
    throw error;
  }
  return stopAll;
}

/** Logs in to the daemon on `port` and keeps its session cookie for the worker `index` */
const logIn = async (port: number, index: number) => {
  const context = await request.newContext({ baseURL: `http://127.0.0.1:${port}/reseek/` });
  const answer = await context.post("api/v0/session", {
    data: { username: "reseek", password: "reseek" }
  });
  if (!answer.ok()) throw new Error(`the login on port ${port} was answered ${answer.status()}`);
  await context.storageState({ path: session(index) });
  await context.dispose();
};

/**
 * The port the daemon names once it has started, read from its log on standard output. A start
 * that fails says what the daemon printed until then
 */
const started = (serve: ChildProcess) =>
  new Promise<number>((resolve, reject) => {
    let port: number | null = null;
    // what it printed before it started, kept for a start that fails
    let printed: string[] | null = [];
    const fail = (why: string) => {
      if (printed === null) return;
      reject(new Error(`${why}:\n${printed.join("\n")}`));
      printed = null;
    };
    const timer = setTimeout(
      () => fail(`the daemon did not start within ${STARTUP_MS / 1000} s`),
      STARTUP_MS
    );
    // read to the end, as a pipe nobody reads would stop the daemon once full
    createInterface({ input: serve.stdout! }).on("line", (line) => {
      if (printed === null) return;
      printed.push(line);
      const listening = /Listening for HTTP requests.*url=http:\/\/[^/\s]*:(\d+)/.exec(line);
      if (listening) port = Number(listening[1]);
      if (!line.includes("reseek started")) return;
      clearTimeout(timer);
      if (port === null) return fail("the daemon started without naming its port");
      printed = null;
      resolve(port);
    });
    // after it exited and every line it printed was read
    serve.on("close", (code, signal) => {
      clearTimeout(timer);
      fail(`the daemon exited with ${signal ?? code} before it started`);
    });
  });

/** Ends serve.sh's standard input, on which it stops the daemon and removes its directory */
const stop = async (serve: ChildProcess) => {
  if (serve.exitCode !== null || serve.signalCode !== null) return;
  const exited = new Promise((done) => serve.once("exit", done));
  serve.stdin!.end();
  const late = setTimeout(() => process.kill(-serve.pid!, "SIGKILL"), STOP_MS);
  await exited;
  clearTimeout(late);
};
