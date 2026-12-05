#!/usr/bin/env node
// The server built for this platform, given the package's firmware.
// Arguments on the command line replace that rather than add to it: --roms
// is the server's one option, so they can only name another directory.
import { spawn } from "node:child_process";
import { accessSync, constants } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

// Every platform package.json's os and cpu admit, by Node's names, and the
// target its server was built for, which names its archive and its folder
// in servers/.
const targets = {
  "linux-x64": "x86_64-unknown-linux-musl",
  "linux-arm64": "aarch64-unknown-linux-musl",
  "darwin-x64": "x86_64-apple-darwin",
  "darwin-arm64": "aarch64-apple-darwin",
  "win32-x64": "x86_64-pc-windows-msvc",
  "win32-arm64": "aarch64-pc-windows-msvc",
};

const here = dirname(fileURLToPath(import.meta.url));
const platform = `${process.platform}-${process.arch}`;
const target = targets[platform];
if (!target) {
  console.error(
    `colophon-mcp: no server for ${platform}. The package carries servers for ${Object.keys(targets).join(", ")} only. On another platform, build the server from its source: https://github.com/tulinmola/colophon-mcp#building`,
  );
  process.exit(1);
}
const executable =
  process.platform === "win32" ? "colophon-mcp.exe" : "colophon-mcp";
const path = join(here, "servers", target, executable);
const args =
  process.argv.length > 2
    ? process.argv.slice(2)
    : ["--roms", join(here, "roms")];

function unstartable(code) {
  console.error(
    `colophon-mcp: cannot start ${path} (${code}). The package is incomplete or damaged: under npx, delete the _npx folder in npm's cache (npm config get cache) and start it again; otherwise install the package again.`,
  );
  process.exit(1);
}

// Where Node can, the server takes this process's place and its standard
// streams, so that the launcher's Node does not stay beside it.
// process.execve is defined on Windows but throws there
// (https://github.com/nodejs/node/blob/v24.0.0/lib/internal/process/per_thread.js),
// and its args are the server's whole argv, the first naming the program
// (execve(2), https://man7.org/linux/man-pages/man2/execve.2.html). Before
// Node 26.1.0 a failed execve(2) aborts the process instead of throwing
// (https://nodejs.org/api/process.html#processexecvefile-args-env), so
// access(2) first asks whether the server may be executed; any other failure
// still aborts.
if (typeof process.execve === "function" && process.platform !== "win32") {
  try {
    accessSync(path, constants.X_OK);
    process.execve(path, [path, ...args]);
  } catch (error) {
    unstartable(error.code);
  }
}

const server = spawn(path, args, { stdio: "inherit" });
// Here this process stands between a client and the server, and a client
// stops the server by closing its input and, if it does not exit, by SIGTERM
// (the protocol's lifecycle, "Shutdown",
// https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle),
// so the signals that stop a process are passed on.
for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"]) {
  process.on(signal, () => server.kill(signal));
}
server.on("error", (error) => unstartable(error.code));
server.on("exit", (code) => {
  process.exitCode = code ?? 1;
});
