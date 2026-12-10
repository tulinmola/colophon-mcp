---
title: States and findings
description: Keeping a machine as it is and returning to it, carrying it to another server in a file, and the journal, hashes and build name that let a finding be made again.
order: 8
---

A finding is what an agent learns about a program, and it should reach others as something they can ask the machine again. The journal, the hashes of the files a machine was opened from, and the build name make that possible.

## States

`state_keep` keeps a copy of everything a machine holds, so an agent can try one thing and then another from the same point:

- its processor, even partway through an instruction, inside a chain of prefixes, where no snapshot has room for it;
- its picture;
- each disc, as the machine has written it;
- the tape, where it has played to, and how far a CPC's tape reel has come up to speed;
- its tick and its journal.

`state_restore` puts the machine back exactly as it was kept, its discs included, even if another disc has gone into a drive since. A run from there goes on as it went on from the moment kept.

Restoring a state drops no other state, so each state is a branch point you can return to. `state_drop` drops one, and `machine_list` lists the states kept of each machine.

A state is kept in the server's memory, beside its machine, at most 64 to a machine. It can be restored only into the machine it was kept from, and goes when its machine is closed or the server ends. States kept while a disc does not change share one copy of the disc.

## The journal

`journal` lists how a machine got where it is. It names the build that runs it and the files it was opened from, each by its SHA-256. It lists every request that opened or changed the machine, in order, each with its arguments and the machine's tick when it began.

Keep a state after BASIC has started, then type a line:

```json
{"name": "machine_open", "arguments": {"machine": "cpc6128"}}
```

```json
{"name": "run", "arguments": {"handle": "cpc6128-1", "frames": 78}}
```

```json
{"name": "state_keep", "arguments": {"handle": "cpc6128-1"}}
```

```json
{
  "handle": "cpc6128-1",
  "state": "state-1",
  "tick": 6141805
}
```

```json
{"name": "type", "arguments": {"handle": "cpc6128-1", "text": "PRINT 2+2\n"}}
```

```json
{"name": "journal", "arguments": {"handle": "cpc6128-1"}}
```

```json
{
  "handle": "cpc6128-1",
  "machine": "cpc6128",
  "files": [
    {"sha256": "31c3668c67bea027dab698ece233c9434d9324f9ba7dac84db58f400b6689562"},
    {"sha256": "ea65e0fb44ee93ede4b6c507509b7e5ddf497fb7155023bea91ef229469fa04d"}
  ],
  "count": 3,
  "entries": [
    {"tick": 0, "tool": "machine_open", "arguments": {"machine": "cpc6128", "crtc_type": 0, "drives": {"A": {"heads": 1}}}},
    {"tick": 0, "tool": "run", "arguments": {"frames": 78}},
    {"tick": 6141805, "tool": "type", "arguments": {"text": "PRINT 2+2\n"}}
  ]
}
```

The files are the 6128's firmware and AMSDOS. Now go back to the state, and type another line:

```json
{"name": "state_restore", "arguments": {"handle": "cpc6128-1", "state": "state-1"}}
```

```json
{"name": "type", "arguments": {"handle": "cpc6128-1", "text": "PRINT 3+3\n"}}
```

```json
{"name": "journal", "arguments": {"handle": "cpc6128-1"}}
```

```json
{
  "count": 3,
  "entries": [
    {"tick": 0, "tool": "machine_open", "arguments": {"machine": "cpc6128", "crtc_type": 0, "drives": {"A": {"heads": 1}}}},
    {"tick": 0, "tool": "run", "arguments": {"frames": 78}},
    {"tick": 6141805, "tool": "type", "arguments": {"text": "PRINT 3+3\n"}}
  ]
}
```

![The machine's ticks as a line from 0, opened and run 78 frames to state-1 at tick 6141805, where it splits in two: one branch types PRINT 2+2, the other PRINT 3+3, each ending at tick 10934129. Each branch's journal lists machine_open, run and its own type](branches.svg)

Restoring a state makes its journal the machine's. A machine opened from a state file carries the state's journal on. So the journal always leads from the machine's opening to where it is now.

The journal leaves out requests that only read, and also snapshots and discs written out, and states kept, saved or dropped.

The same requests, made in the same order on the same build with the same files, give a machine that is exactly like the first. A long journal comes a page at a time: as many entries as 8192 characters hold, and at least one.

### How an entry is written

An entry writes its arguments in one form, whatever form the request gave them in:

- An address, a port, and a byte that a condition's `value` or `value_to` gives: in hexadecimal after `&`.
- A location: as an answer writes it. A path: absolute.
- A register of the PSG or the 6845: as a number.
- A range of one address, register or byte: as that one. A byte tested from 0 to 255, and a `changes` that is false: left out.
- `when`'s bytes: as pairs of capital digits, or `??`, with a space between each.
- A CPC's `machine_open`: with its 6845's type and its drives, even where the request named neither.
- A snapshot, a disc or a tape read: by its SHA-256 as well. A file that a run or a call wrote: as `written`, by its path and SHA-256.

An entry keeps a capture's `cpu.sp` and `cpu.pc`, and the values `set` and `call` write, as they were given.

## State files

`state_save` writes a state to a file, and `machine_open`, given the file, opens a new machine as the state was. So a machine outlasts the server that ran it, and one worker can start where another stopped. Open the same file again for another machine, to try alternatives side by side in one server.

The file's first line is JSON. It names the build that wrote the file, the machine, the tick, the files the machine was opened from, and the journal. It gives every field of the machine by the name `inspect` reads it by. Then come the machine's buffers, byte for byte: the RAM, the picture, each disc's image and the tape's.

A machine read from the file is opened like any other, with its 6845 of the state's type. Then each field is written through the checks `set` makes. Its drives, and the disc in each, are as the file says, so `machine_open` takes no `drives` with a state. A tape is opened again and played from its start, until its reader is where the file's was.

The machine takes the state's journal, which names the files the state's machine was opened from: its firmware and any snapshot. `machine_open`'s answer names the files read to open this machine: the firmware and the state file.

Only the build that wrote a state file opens it, with firmware of the same hash. A field is read by its name, and nothing promises that another build gives a name the same meaning. On any other build, make the machine again from the journal in the file's first line.

## Files and their hashes

`machine_open` answers with every file it read to open the machine, its firmware and any snapshot or state file, each by its path and the SHA-256 of what it held. `disc_insert` and `tape_insert` name their files the same way. A finding names its copy of a program by that hash, and a file that changed between two openings gives two hashes.

Paths are read and written on the file system the server runs on. A relative path is taken from the server's working directory. The answers and the journal name a file by its absolute path, so a journal can be replayed from any working directory. A file that cannot be reached is refused, with its path and the working directory. Anything at a path that is not a file is refused without being read.

## The build name

The server names its build in the `_meta` of its answers to `tools/list`, `tools/call` and `server/discover`, as the 2026-07-28 revision asks of every result and the older ones allow. A tool's refusal carries it too. In the revisions 2025-11-25 and 2025-06-18, the answer to `initialize` also names it, in `serverInfo`. A ping's answer, a protocol error, and the empty answers for what the server does not offer carry no build name.

The build name is the package's version, then the commit of this repository and the commit of the emulator it was compiled from:

```
<version>+mcp.<commit>[.dirty].emulator.<commit>[.dirty]
```

`.dirty` marks a repository whose compiled files differ from its commit. Here those are the sources, the bridge, the build script and the files that pin the crates and the toolchain. In the emulator they are its `src/`. An untracked file there counts too, and so does an ignored file of a kind the build compiles. A change anywhere else does not mark the build. Where a repository is not a git checkout of its own, or git cannot read it, its commit is `none`. A copy unpacked inside another repository's checkout is not a checkout of its own.

A finding can be made again only from a build that carries no mark and names commits the published repositories hold. Make a finding from any other build again on such a build before you share it.

What states and journals cannot do is on [the limits](../limits.en.md#states-and-findings).
