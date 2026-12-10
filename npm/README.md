# Colophon MCP

An agent has no eyes on the glass and no fingers on the keys, and what it learns of a machine is what it asks for. This server is where it asks. It opens an Amstrad CPC 464, 664 or 6128, or a ZX Spectrum 48K or +2, for an AI agent to run, stop and type at, and to read its memory and see its screen, over the [Model Context Protocol](https://modelcontextprotocol.io).

The package holds the server built for six platforms: Linux, macOS and Windows, each on x86-64 and on 64-bit ARM. It also holds the firmware the server reads, and starts the server built for your platform. Add it to Claude Code or Codex with:

```sh
claude mcp add colophon -- npx -y colophon-mcp
codex mcp add colophon -- npx -y colophon-mcp
```

For any other client, give the command `npx` with the arguments `-y colophon-mcp`. The first start fetches about 12 MB, so a client that waits only briefly for a server may give up on it the first time; start it again.

[Installing the server](https://github.com/tulinmola/colophon-mcp/blob/main/docs/install.en.md) gives the configuration for each client. [Tasks](https://github.com/tulinmola/colophon-mcp/blob/main/docs/tasks/index.en.md) shows what an agent asks the server, and [the server's documentation](https://github.com/tulinmola/colophon-mcp/blob/main/docs/index.en.md) explains the rest.

The server is under the MIT licence. The firmware is not: it is the machines' own, carried under the permissions Amstrad and Locomotive Software gave emulators in 1999, which `NOTICE` quotes.
