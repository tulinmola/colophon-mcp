---
title: Installing the server
description: Adding the server to a client, from npm or from a release's archive, with the firmware it reads, and what the package lacks.
order: 1
---

A release is the server packed for travel: built and tested on each platform it is for, and carried with the firmware it reads, so a client only has to be told what to start.

## From npm

The npm package `colophon-mcp` holds the server for six platforms: Linux, macOS and Windows, each on x86-64 and on 64-bit ARM. It starts the right one for your platform and gives it the package's firmware. Start it with `npx`, which comes with Node.js and fetches the package the first time:

```sh
npx -y colophon-mcp
```

Each client below is given that command. To keep a client on one version, give it `npx -y colophon-mcp@0.5.2` instead.

A version on npm holds the servers of the GitHub release of the same version, so it reports the same build name. A version that the release workflow published also carries npm's record of where it was built ([trusted publishing](https://docs.npmjs.com/trusted-publishers)).

To give the server firmware of your own, add `--roms` and a directory after the package's name.

## Adding it to a client

### Claude Code

```sh
claude mcp add colophon -- npx -y colophon-mcp
```

This adds the server to the project you run it in. Add `--scope user` before the name, `colophon`, to add it to every project ([Claude Code's MCP documentation](https://code.claude.com/docs/en/mcp)).

### Claude Desktop

Add the server to `claude_desktop_config.json` ([Connect to local MCP servers](https://modelcontextprotocol.io/docs/develop/connect-local-servers)):

| System | File |
| --- | --- |
| macOS | `~/Library/Application Support/Claude/claude_desktop_config.json` |
| Windows | `%APPDATA%\Claude\claude_desktop_config.json` |
| Linux | `~/.config/Claude/claude_desktop_config.json` |

```json
{
  "mcpServers": {
    "colophon": {
      "command": "npx",
      "args": ["-y", "colophon-mcp"]
    }
  }
}
```

### Codex

```sh
codex mcp add colophon -- npx -y colophon-mcp
```

This writes the server into `~/.codex/config.toml`, under `[mcp_servers.colophon]` ([Codex's MCP documentation](https://learn.chatgpt.com/docs/extend/mcp?surface=cli)).

### VS Code

```sh
code --add-mcp '{"name":"colophon","type":"stdio","command":"npx","args":["-y","colophon-mcp"]}'
```

This adds the server to your user profile. To add it to one workspace instead, name it as a key under `servers` in the workspace's `.vscode/mcp.json`, with the same `type`, `command` and `args` ([VS Code's MCP configuration reference](https://code.visualstudio.com/docs/agents/reference/mcp-configuration)).

### Cursor

Add the server under `mcpServers` in `~/.cursor/mcp.json` for every project, or in a project's `.cursor/mcp.json` for that one. Use the same shape as Claude Desktop, with `"type": "stdio"` beside `command` ([Cursor's MCP documentation](https://cursor.com/docs/context/mcp)).

### Zed

Add the server under `context_servers` in Zed's settings, which the command `zed: open settings file` opens ([Zed's MCP documentation](https://zed.dev/docs/ai/mcp)):

```json
{
  "context_servers": {
    "colophon": {
      "command": "npx",
      "args": ["-y", "colophon-mcp"]
    }
  }
}
```

### A cloud session

Claude Code on the web starts the servers named in a repository's `.mcp.json`, for a session on that repository. Its default network, Trusted, reaches `registry.npmjs.org` ([Claude Code's cloud environments](https://code.claude.com/docs/en/cloud-environments)). Name the server in `.mcp.json` as Claude Desktop's configuration does:

```json
{
  "mcpServers": {
    "colophon": {
      "command": "npx",
      "args": ["-y", "colophon-mcp"]
    }
  }
}
```

## From a release

Each release on the [releases page](https://github.com/tulinmola/colophon-mcp/releases) has an archive for each platform, built and tested on a machine of that platform:

| Platform | Archive |
| --- | --- |
| Linux, x86-64 | `colophon-mcp-x86_64-unknown-linux-musl.tar.gz` |
| Linux, 64-bit ARM | `colophon-mcp-aarch64-unknown-linux-musl.tar.gz` |
| macOS, Apple silicon | `colophon-mcp-aarch64-apple-darwin.tar.gz` |
| macOS, Intel | `colophon-mcp-x86_64-apple-darwin.tar.gz` |
| Windows, x86-64 | `colophon-mcp-x86_64-pc-windows-msvc.zip` |
| Windows, 64-bit ARM | `colophon-mcp-aarch64-pc-windows-msvc.zip` |

An archive holds one folder with the archive's name. In it are:

- the server, `colophon-mcp`, or `colophon-mcp.exe` on Windows;
- `roms`, the firmware it reads, as the emulator fetches it;
- the licence;
- `NOTICE`.

The firmware is not under the licence. It is the machines' own, carried under the permissions Amstrad and Locomotive Software gave emulators in 1999, which `NOTICE` quotes.

A Linux server is linked statically, so it runs on any Linux distribution, whatever its C library. A Windows server runs without Microsoft's Visual C++ runtime installed.

A release is built from published commits with no uncommitted changes. So [its build name](findings/index.en.md#the-build-name), which the release notes also give, carries no mark, and a finding made on it can be shared as it is.

### Checking and unpacking an archive

`SHA256SUMS`, beside the archives, holds their hashes. GitHub's command line checks that an archive was built by this repository's release workflow:

```sh
gh attestation verify colophon-mcp-aarch64-apple-darwin.tar.gz --repo tulinmola/colophon-mcp
```

On macOS or Linux, fetch and unpack an archive with:

```sh
curl -fsSLO https://github.com/tulinmola/colophon-mcp/releases/latest/download/colophon-mcp-aarch64-apple-darwin.tar.gz
tar -xzf colophon-mcp-aarch64-apple-darwin.tar.gz
```

On Windows, in PowerShell:

```powershell
Invoke-WebRequest "https://github.com/tulinmola/colophon-mcp/releases/latest/download/colophon-mcp-x86_64-pc-windows-msvc.zip" -OutFile "colophon-mcp-x86_64-pc-windows-msvc.zip"
Expand-Archive "colophon-mcp-x86_64-pc-windows-msvc.zip" -DestinationPath .
```

`latest/download` takes the newest release. `download/v0.5.2`, or another release's tag, takes that release.

### Giving an archive's server to a client

Give the client the server's absolute path as the command, in place of `npx -y colophon-mcp`. Give it `--roms` and the absolute path of the `roms` folder beside the server as arguments. For the Apple silicon archive unpacked in `/path/to`, the Claude Code command is:

```sh
claude mcp add colophon -- /path/to/colophon-mcp-aarch64-apple-darwin/colophon-mcp --roms /path/to/colophon-mcp-aarch64-apple-darwin/roms
```

and Claude Desktop's configuration is:

```json
{
  "mcpServers": {
    "colophon": {
      "command": "/path/to/colophon-mcp-aarch64-apple-darwin/colophon-mcp",
      "args": ["--roms", "/path/to/colophon-mcp-aarch64-apple-darwin/roms"]
    }
  }
}
```

In JSON, double the backslashes of a Windows path.

## The firmware

The server reads its firmware from the directory given with `--roms`. The npm package gives it its own, and an archive carries it in `roms`. A server built from source, as the [README](https://github.com/tulinmola/colophon-mcp#building) explains, reads the firmware that the emulator's `make roms` fetches into its checkout:

```sh
target/release/colophon-mcp --roms ../colophon-emulator/roms
```

| File | What it holds |
| --- | --- |
| `cpc6128.rom`, `cpc664.rom`, `cpc464.rom` | Each CPC's operating system, followed by BASIC |
| `amsdos.rom` | AMSDOS, for the machines with a disc interface |
| `spectrum48.rom` | The 48K's ROM |
| `spectrumplus2-0.rom`, `spectrumplus2-1.rom` | The +2's two 16K ROMs: the editor's, and 48K BASIC |

The server reads a file when it opens a machine that needs it. So a missing file is reported then, by name, and nothing else is refused because of it. A file must be the size of the firmware it is named for, as the emulator's command line also requires.

## Protocol versions

The server speaks the protocol's revisions 2026-07-28, 2025-11-25 and 2025-06-18:

- **A request that names its revision in its `_meta`**, as every request does in 2026-07-28, is answered in that revision. This includes `server/discover`.
- **A client that opens with `initialize`** is answered in 2025-11-25 or 2025-06-18, as it asks, and in 2025-11-25 if it asks for any other.
- **A request in a revision the server does not speak** is refused, with the list of those it does.

## What the package lacks

**Few ways to install it.** Only npm carries the server. Neither the protocol's registry nor any client's catalogue lists it, so you give each client its command by hand.

**Node.js for `npx`.** Without Node.js, use a release's archive, which starts the server directly.

**A large first fetch.** The package holds every platform's server, so the first `npx -y colophon-mcp` fetches about 12 MB, which unpack to about 36 MB. A client that waits only briefly for a server to start may give up on it the first time.

**npm's process beside the server.** `npx` keeps npm's own process running beside each server it starts, for as long as the server runs. That process took about 94 MB under Node 26 on the machine this was measured on, where the server took about 6 MB before it opened a machine.

**The launcher's own process, on some systems.** Where it can, the package's launcher hands its process to the server ([`process.execve`](https://nodejs.org/api/process.html#processexecvefile-args-env)). Elsewhere it stays beside the server, taking about 51 MB more:

| System | Node.js | The launcher |
| --- | --- | --- |
| Linux, macOS | 22.15 or later, except 23.0 to 23.10 | Hands its process to the server |
| Linux, macOS | Any other | Stays beside the server |
| Windows | Any | Stays beside the server |

The release workflow checks the handover under Node 24, on Linux and macOS and on both processors. No release has been tried under Node 22.

These costs are paid once per server. One server holds as many machines as an agent opens, and runs them at once.

**No build record for 0.1.0.** npm lets a workflow publish a package only once the package exists ([`npm trust`](https://docs.npmjs.com/cli/v12/commands/npm-trust)). So 0.1.0 was published by hand, from the release's archives, and the archives' attestations vouch for the servers it holds.

**Few clients tried.** Claude Code on Linux x86-64 is the only client yet seen to start the package and use it: given `npx -y colophon-mcp`, it fetched 0.1.0 and ran a CPC 6128. None of the other clients above has been tried, nor any client on macOS or Windows. Before publishing a package, the release workflow starts it through `npx` on each of the six platforms, as a client would, and checks its build name. 0.1.0, published by hand, was started that way on Linux x86-64 only.

**No cloud session tried.** No cloud session has started the server yet. The Trusted network reaches `registry.npmjs.org`, so `npx` should fetch the package there, but that is untried.

**No signed releases.** No release is notarized by Apple or signed with a certificate Windows trusts. macOS marks an archive fetched through a browser as downloaded, and may refuse to run the server unpacked from it. To lift the mark, run `xattr -d com.apple.quarantine colophon-mcp` in the server's folder. An archive fetched with `curl`, as above, is not marked.

**Other platforms.** On any other platform, build the server from source, against a checkout of the emulator beside it, as the [README](https://github.com/tulinmola/colophon-mcp#building) explains.
