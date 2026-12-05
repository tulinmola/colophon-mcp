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

// Where Node can, the server takes this process's place, so that no launcher
// stands beside it and the signals sent to this process, SIGKILL among them,
// reach the server itself; under npx, npm's own process still stands between
// a client and the server. process.execve was added in Node 22.15.0 and
// 23.11.0, is "not available on Windows or IBM i", and keeps "the standard
// input, standard output and standard error file descriptor"
// (https://nodejs.org/api/process.html#processexecvefile-args-env). Its
// second argument is the server's whole argv, whose first string "should
// contain the filename associated with the file being executed" (execve(2),
// https://man7.org/linux/man-pages/man2/execve.2.html). Before Node 26.1.0 a
// failed execve(2) aborted the process rather than throwing, so access(2)
// first asks whether the server is there and may be executed; a file that
// may be executed but holds no program still aborts the process in execve.
if (typeof process.execve === "function" && process.platform !== "win32") {
  try {
    accessSync(path, constants.X_OK);
    process.execve(path, [path, ...args]);
  } catch (error) {
    unstartable(error.code);
  }
}

const server = spawn(path, args, { stdio: "inherit" });
// Where the server cannot take this process's place, this process stands
// between it and a client, which stops the server by closing its input and,
// if it does not exit, by SIGTERM (the protocol's lifecycle, "Shutdown",
// https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle),
// so the signals this process receives are passed on.
for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"]) {
  process.on(signal, () => server.kill(signal));
}
server.on("error", (error) => unstartable(error.code));
server.on("exit", (code) => {
  process.exitCode = code ?? 1;
});
