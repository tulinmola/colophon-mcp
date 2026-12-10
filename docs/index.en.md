---
title: The MCP server
description: An MCP server that lets an AI agent open, run, stop and read emulated Amstrad CPCs and ZX Spectrums, and reproduce every result from a journal.
---

An agent has no eyes on the glass and no fingers on the keys, and what it learns of a machine is what it asks for. This server is where it asks. It runs emulated Amstrad CPCs and ZX Spectrums for an AI agent, over the [Model Context Protocol](https://modelcontextprotocol.io). The agent opens a machine, runs it, types at it, stops it where it wants, and reads its memory and its screen.

## A first session

Your agent sends the server's requests itself: you ask it in words, such as "open a 6128 and type PRINT 2+2". The pages show the requests so that you can see what it can ask.

These four requests open a CPC 6128, wait for BASIC, type a line and take a screenshot. Each is a `tools/call` request: the tool's `name` and its `arguments`.

Open a machine. The answer gives its handle, which every later request uses:

```json
{"name": "machine_open", "arguments": {"machine": "cpc6128"}}
```

```json
{
  "handle": "cpc6128-1",
  "machine": "cpc6128",
  "tick": 0
}
```

Run it for 78 frames, about 1.5 seconds of the machine's time, while its firmware starts:

```json
{"name": "run", "arguments": {"handle": "cpc6128-1", "frames": 78}}
```

```json
{
  "ticks": 6141805,
  "frames": 78,
  "stopped": "frames"
}
```

Type a line of BASIC. `\n` presses RETURN:

```json
{"name": "type", "arguments": {"handle": "cpc6128-1", "text": "PRINT 2+2\n"}}
```

Take a screenshot:

```json
{"name": "monitor", "arguments": {"handle": "cpc6128-1"}}
```

```json
{
  "width": 768,
  "height": 544,
  "whole": true
}
```

![A CPC 6128's monitor after PRINT 2+2: the start-up message, Ready, the typed line, 4 and Ready again, in yellow on blue](pictures/monitor.png)

A machine runs only when a request asks it to, and no clock decides how far. So the same requests, on the same build with the same files, always give the same answers.

## The machines

| Name | Machine |
| --- | --- |
| `cpc464` | Amstrad CPC 464 |
| `cpc664` | Amstrad CPC 664 |
| `cpc6128` | Amstrad CPC 6128 |
| `spectrum48` | Sinclair ZX Spectrum 48K |
| `spectrumplus2` | Sinclair ZX Spectrum +2, the grey 128K model |

`machine_open` takes one of these names, and has no default. Several machines can be open at once, each with its own handle, so an agent can run two releases of a game side by side.

## The pages

Start with [Installing](install.en.md), then [Tasks](tasks/index.en.md). The other pages explain what the tools do and how they fit together.

| Page | What it covers | Tools |
| --- | --- | --- |
| [Installing](install.en.md) | Adding the server to your client | |
| [Tasks](tasks/index.en.md) | Worked examples, from reaching BASIC to finding where a program keeps a value | |
| [Machines](machines.en.md) | Opening machines, reading and writing their registers, discs, tapes and snapshots | `machine_open`, `machine_list`, `machine_close`, `inspect`, `set`, `disc_insert`, `disc_save`, `tape_insert`, `snapshot_save` |
| [Running](running.en.md) | Running by frames, ticks or instructions, calling routines, pressing keys and typing | `run`, `step`, `call`, `type` |
| [Conditions](conditions/index.en.md) | Stopping a run where something happens, and listing or counting what happens | `until`, `gather` and `count`, in `run` and `call` |
| [Memory](memory/index.en.md) | Addresses and locations, and reading, writing, searching, comparing and disassembling memory | `peek`, `poke`, `find`, `compare`, `disassemble` |
| [Pictures](pictures/index.en.md) | The screen, and a CPC's memory drawn as a picture | `monitor`, `screen` |
| [States and findings](findings/index.en.md) | Keeping and restoring a machine, state files, the journal and the build name | `state_keep`, `state_restore`, `state_save`, `state_drop`, `journal` |
| [Limits](limits.en.md) | What the server does not do, and what that costs you | |
| [Evidence](evidence.en.md) | The tests that check these pages | |

Your client also reads two things from the server. Each tool's description is the reference for calling it. The server's instructions say what the tools are for and what holds across them; a client may give them to the agent, as Claude Code does.

## Terms

| Term | Meaning |
| --- | --- |
| Handle | The name `machine_open` gives a machine, such as `cpc6128-1` |
| Tick | One cycle of the machine's clock |
| Frame | One picture on the monitor, ended by the retrace that returns the beam to the top |
| Address | A byte as the processor reaches it in its 64K, such as `&C000`, through whatever is paged in |
| Location | A byte of one of the machine's memories, such as `ram &1C123`, whatever is paged in |
| Condition | What a run watches for: an instruction, a memory access, a port or a chip's register |
| Match | One time a condition is met |
| State | A copy of a machine, kept in the server's memory to return to |
| State file | A state saved to a file, which only the build that wrote it opens |
| Journal | The requests that changed a machine, in order, each with its tick |
| Build name | The server's version and the commits it was built from |
| Finding | What an agent learns about a program, with what it takes to check it again: the files by their hashes, the build name and the journal |

### Chips and manuals

| Name | What it is |
| --- | --- |
| 6845 | A CPC's video chip, the CRTC, which times its picture |
| Gate Array | A CPC's chip that sets the screen's mode and colours, and pages its ROMs in and out |
| PPI | A CPC's 8255, which joins the processor to the PSG, the keyboard and the cassette |
| PSG | The sound chip of a CPC and a +2, an AY-3-8912 |
| ULA | A Spectrum's chip that draws the picture and reads the keyboard and the tape |
| AMSDOS | The disc system in the ROM of a 664 and a 6128 |
| SOFT 968 | Amstrad's manual of the CPC's firmware |
| The Compendium | Longshot's study of the 6845's types, the Amstrad CPC CRTC Compendium |

## Numbers

Addresses, ports and bytes are written in hexadecimal after `&`, as Amstrad's manuals write them: `&C000` is 49152. A location adds its memory's name, `ram &1C123`, with 5 digits past `&FFFF`.

A register of the PSG or the 6845 is a decimal number, `7` or `12`, as SOFT 968 and the chips' datasheets number them.

The bytes that `peek`, `compare` and `disassemble` answer with, and that `poke` and `find` take, are strings of hexadecimal pairs: `C341B9`. `inspect` and `set` use JSON numbers, `true` and `false`, and an enumeration's names.
