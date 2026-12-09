---
title: States and findings
description: Keeping a machine as it stands and putting it back there, carrying it to another server in a file, and the journal, hashes and build name a finding is made again from.
order: 8
---

A finding is to leave as something the machine can be asked again. The journal, the hashes of the files a machine was built from, and the name of the build are what let it.

## States

`state_keep` keeps everything a machine holds, so an agent can try one thing and then another from the same place:

- its processor, inside an instruction if a run left it in a chain of prefixes, where no snapshot has room for it;
- its picture;
- each disc as it has been written;
- the tape where it has played to, and how far a CPC's reel has come up to speed;
- its tick and its journal.

`state_restore` puts the machine back exactly so, its discs among it though another disc has taken a drive since, and a run from there goes on as it went on from the moment kept. Restoring a state drops no other: each is a branch to come back to. `state_drop` lets one go, and `machine_list` names those held of each machine.

A state is held in the server's memory, beside its machine, at most 64 to a machine. It is restored into that machine alone, because it holds the machine's own pointers, a CPC's into itself, and goes with its machine or with the server. States kept while a disc does not change share one copy of it.

## State files

`state_save` writes a state to a file, and `machine_open`, given the file, builds a new machine as the state was. A machine so outlasts the server that ran it, and one worker begins where another left off. Given the file again, it builds another, so alternatives tried from one place run side by side in one server.

The file holds no pointer, nor an address held as a number. Its first line is JSON. It names the build that wrote it, the machine, the tick, the files the machine was built from and the journal, and gives every field of the machine by the name `inspect` reads it by, and the drives' discs, the deck and its reader by their headers' names. The buffers follow it byte for byte: the RAM, the picture, each disc's image and the tape's.

A machine read from the file is built as any is, its 6845 of the type the state's was, then written field by field through the checks `set` makes, so every pointer is the new machine's own. Its drives and the disc in each are as the file says, so `machine_open` takes no `drives` beside a state. A tape is opened again and played from its start until its reader stands as the file's stood.

The machine takes the state's journal, and with it the files that journal names, the firmware and the snapshot the state's machine was built from. `machine_open`'s answer names the files read to build this one: the firmware and the state file. A disc read from the file is held to the bounds the emulator's floppy.c trusts of a disc it laid out itself.

Only the build that wrote the file opens it, on firmware of the same hash, because a field is read by its name and nothing promises another build gives a name the same meaning. On any other build, the journal in the file's first line makes the machine again.

## The journal

`journal` lists how a machine came to stand where it does. It names the build that runs it and the files it was built from, each by its SHA-256, and every request that stood it up or changed it, in order, each with its arguments and the machine's tick as it began.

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
{"handle": "cpc6128-1", "state": "state-1", "tick": 6141805}
```

```json
{"name": "type", "arguments": {"handle": "cpc6128-1", "text": "PRINT 2+2\n"}}
```

```json
{"name": "journal", "arguments": {"handle": "cpc6128-1"}}
```

```json
{"handle": "cpc6128-1", "machine": "cpc6128", "files": [{"sha256": "31c3668c67bea027dab698ece233c9434d9324f9ba7dac84db58f400b6689562"}, {"sha256": "ea65e0fb44ee93ede4b6c507509b7e5ddf497fb7155023bea91ef229469fa04d"}], "count": 3, "from": 0, "entries": [{"tick": 0, "tool": "machine_open", "arguments": {"machine": "cpc6128", "crtc_type": 0, "drives": {"A": {"heads": 1}}}}, {"tick": 0, "tool": "run", "arguments": {"frames": 78}}, {"tick": 6141805, "tool": "type", "arguments": {"text": "PRINT 2+2\n"}}]}
```

```json
{"name": "state_restore", "arguments": {"handle": "cpc6128-1", "state": "state-1"}}
```

```json
{"name": "journal", "arguments": {"handle": "cpc6128-1"}}
```

```json
{"count": 2, "entries": [{"tick": 0, "tool": "machine_open", "arguments": {"machine": "cpc6128", "crtc_type": 0, "drives": {"A": {"heads": 1}}}}, {"tick": 0, "tool": "run", "arguments": {"frames": 78}}]}
```

A restore makes the journal the state's, and a machine stood up from a state file carries the state's on, so the journal is always the way from the machine's opening to where it stands. Reads are not entered, nor snapshots and discs written out, nor states kept, written or let go.

The same requests made in the same order, on the same build and with the same files, make a machine that stands as the first stands. A long journal is answered a page at a time, as many entries as 8192 characters hold, and one at least.

### How an entry is written

An entry writes its arguments in one form, whatever form the request gave them in:

- An address, a port, and a byte a condition's `value` or `value_to` gives, in hexadecimal after `&`.
- A location as an answer writes it, and a path absolute.
- A register of the PSG or the 6845 as a number.
- A range of one address, register or byte as that one; a byte tested from 0 to 255, and a `changes` that is false, left out.
- `when`'s bytes as pairs of capital digits, or `??`, a space between each.
- A CPC's `machine_open` with its 6845's type and its drives, even where it named neither.
- A snapshot, a disc or a tape read named by its SHA-256 as well, and a file a run or a call wrote, as `written`, by its path and SHA-256.

An entry keeps a capture's `cpu.sp` and `cpu.pc`, and the values `set` and `call` write, as they were given.

## Files by their hashes

`machine_open` answers with every file read to build the machine, its firmware and its snapshot or its state file, each by its path and the SHA-256 of what it held, and `disc_insert` and `tape_insert` name their files the same way. A finding names its copy by that hash, and a file changed between two openings gives two hashes.

A path is read and written on the file system the server runs on, from its working directory if it is relative. The answers and the journal name a file by its absolute path, so a journal is made again from anywhere. A file that cannot be reached is refused with that path and the working directory, and anything there but a file is refused unread.

## The name of the build

The server names itself and its build in the `_meta` of its answers to `server/discover`, `tools/list` and `tools/call`, as the 2026-07-28 revision asks of every result and the older ones allow, and in the `serverInfo` of its answer to `initialize`. A ping's answer does not, nor an error, nor the empty answers the protocol's library gives for what the server does not offer.

The name is the package's version, then the commit of this repository and the commit of the emulator it was compiled from:

```
<version>+mcp.<commit>[.dirty].emulator.<commit>[.dirty]
```

`.dirty` follows a commit whose files differ from the build's, an untracked file among them, or an ignored file of a kind the build compiles. Here those are the sources, the bridge, the build script and the files that pin the crates and the toolchain; in the emulator, its `src/`. A change anywhere else in either repository does not mark the build, because nothing compiled from it changed. Where a repository is not a checkout of its own, the commit is `none`.

A finding can be made again only on a build that is unmarked and names commits the published repositories hold. One made on any other build is made again on such a build before it leaves.

What states and journals cannot do is on [the limits](limits.en.md#states-and-findings).
