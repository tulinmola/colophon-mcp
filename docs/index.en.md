---
title: The MCP server
description: Old machines handed to an agent over the Model Context Protocol, to stand up, run, stop, watch, read, write and keep, and every request kept in a journal a finding is made again from.
---

An agent has no eyes on the glass and no fingers on the keys, and what it learns of a machine is what it asks for. This server is where it asks. It speaks the [Model Context Protocol](https://modelcontextprotocol.io) over its standard input and output, to one client at a time, and holds as many machines as that client stands up, each behind a handle of its own.

## The pages

- [Installing the server](install.en.md): the package, the releases, and the line each client is given.
- [Tasks](tasks.en.md): worked examples, request by request.
- [Machines](machines.en.md): standing a machine up, reading and writing what it holds, discs, tapes and snapshots.
- [Running](running.en.md): ticks, frames, steps, calls, keys and typing.
- [Conditions](conditions.en.md): stopping, gathering and counting what a run does.
- [Memory](memory.en.md): addresses and locations, and reading, searching, comparing and disassembling.
- [Pictures](pictures/index.en.md): the monitor, and a CPC's memory drawn.
- [States and findings](findings.en.md): states, state files, the journal and the build's name.
- [Limits](limits.en.md): what the server does not do, and what that costs.
- [Evidence](evidence.en.md): the tests that hold these pages.

## The tools

| Tool | What it does | Page |
| --- | --- | --- |
| `machine_open` | Stands a machine up, from power-on, a snapshot or a state file | [Machines](machines.en.md) |
| `machine_list` | Names the machines standing and the states kept of each | [Machines](machines.en.md) |
| `machine_close` | Puts a machine away, with its states | [Machines](machines.en.md) |
| `run` | Runs by frames or ticks, stopping, gathering or counting | [Running](running.en.md) |
| `step` | Runs by instructions | [Running](running.en.md) |
| `call` | Runs a routine of the machine's own until it returns | [Running](running.en.md) |
| `type` | Types text at the keyboard | [Running](running.en.md) |
| `inspect` | Reads the machine's registers and chips by path | [Machines](machines.en.md) |
| `set` | Writes them | [Machines](machines.en.md) |
| `peek` | Reads memory | [Memory](memory.en.md) |
| `poke` | Writes memory | [Memory](memory.en.md) |
| `find` | Searches memory for bytes or text | [Memory](memory.en.md) |
| `compare` | Lists where memory differs from a state or another machine | [Memory](memory.en.md) |
| `disassemble` | Reads memory as instructions | [Memory](memory.en.md) |
| `monitor` | Shows the picture on the monitor | [Pictures](pictures/index.en.md) |
| `screen` | Draws a CPC's memory as a picture | [Pictures](pictures/index.en.md) |
| `disc_insert` | Puts a disc in a CPC's drive | [Machines](machines.en.md) |
| `disc_save` | Writes a CPC's disc out as an image | [Machines](machines.en.md) |
| `tape_insert` | Puts a tape in the deck | [Machines](machines.en.md) |
| `snapshot_save` | Writes the machine to a snapshot | [Machines](machines.en.md) |
| `state_keep` | Keeps the machine as it stands | [States and findings](findings.en.md) |
| `state_restore` | Puts it back there | [States and findings](findings.en.md) |
| `state_save` | Writes a state to a file | [States and findings](findings.en.md) |
| `state_drop` | Lets a state go | [States and findings](findings.en.md) |
| `journal` | Lists what has been done to the machine | [States and findings](findings.en.md) |

Each tool's description is the reference for calling it, and an agent reads the descriptions from the server. Beside the descriptions the server sends its instructions, which a client may set before the model as a session opens: what the tools are for, and what holds across them.

## The terms

| Term | Meaning |
| --- | --- |
| Handle | A machine's name in the server, given by `machine_open`: `cpc6128-1` |
| Tick | One cycle of a machine's clock |
| Frame | One picture on the monitor, ended by its retrace |
| Address | Where the processor reaches a byte: `&C123` |
| Location | A byte of one of the machine's memories, whatever is paged in: `ram &1C123` |
| Condition | What a run stops at, gathers or counts |
| Match | One time a condition is met |
| Place | Where a count tallies matches: an address, a location, a port or a register |
| Range | Places of one kind that follow one another |
| Capture | What a match reads from the machine as it is made |
| State | The machine as it stood, kept in the server's memory |
| State file | A state written to a file, for the build that wrote it |
| Journal | The requests that changed a machine, in order, with their ticks |
| Build name | The server's version and the commits it was built from |

## How numbers are written

An answer writes an address or a port in hexadecimal after `&`, `&BB06`, and a byte a run gathers the same way, `&3E`, as a CPC's own manuals write them. A location is its memory's name and its offset, `ram &1C123`, with five digits past `&FFFF`. A register of a PSG or a 6845 is a number, `7` or `12`, as SOFT 968 and the chip's datasheet number them.

The bytes `peek`, `compare` and `disassemble` answer are pairs of hexadecimal digits, as `poke` and `find` take them. `inspect` and `set` answer in numbers, `true` or `false`, and an enumeration's name.

## The protocol

A request that names its revision in its `_meta`, as the 2026-07-28 revision has every request do, is answered in the revision it names, `server/discover` among them. A client that opens with `initialize` instead is answered in 2025-11-25 or 2025-06-18, as it asks, and in 2025-11-25 if it asks for any other. A request in a revision the server does not speak is refused with the ones it does.
