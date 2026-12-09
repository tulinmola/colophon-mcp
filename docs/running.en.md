---
title: Running
description: How a machine moves, by frames, ticks or instructions, through a routine of its own and at its keyboard, and how far one request takes it.
order: 4
---

A machine stands still between requests. Only `run`, `step`, `call` and `type` move it, and each says how far it went.

## Ticks

A tick is one cycle of the machine's clock: 4MHz on a CPC, 3.5MHz on a 48K and 3.546895MHz on a +2. Every request that moves a machine answers with the ticks it ran, the frames the monitor retraced in them, and `tick`, the machine's count since it was stood up, from power-on or from its snapshot.

```json
{"name": "machine_open", "arguments": {"machine": "cpc6128"}}
```

```json
{"name": "run", "arguments": {"handle": "cpc6128-1", "frames": 78}}
```

```json
{"ticks": 6141805, "frames": 78, "settled": true, "tick": 6141805, "pc": "&B941", "stopped": "frames"}
```

The same requests on the same machine, the same files and the same build give the same answers. `state_restore` puts a machine back at a tick it stood at before, and a machine stood up from a state file begins at the state's tick.

## Frames

A run goes by `frames` or by `ticks`. A frame is the monitor's: it ends as the retrace sends the beam to the top-left corner, so a run by frames leaves a whole picture. A run by ticks runs that many, which is how the emulator's command line counts its frames:

| Machine | Standard frame |
| --- | --- |
| A CPC | 79872 ticks |
| `spectrum48` | 69888 ticks |
| `spectrumplus2` | 70908 ticks |

A CPC's frame is whatever its 6845 is programmed to make, and it may never come. A run by frames is therefore held to twice a standard frame's ticks for each frame asked.

## Where a run ends

A run ends between instructions, a few ticks past what was asked if the instruction standing there runs on. The exception is a chain of `DD` and `FD` prefixes, which is no instruction until it is done: a run that ends inside one answers `"settled": false`.

A run stops sooner at a `HALT` that leaves interrupts disabled, and answers `"stopped": "halted"`. IFF1, the processor's flip-flop that lets an interrupt in, is clear and shuts it out, and no machine here raises the non-maskable one, so nothing the machine does carries it further. Typing does not stop there, and takes its ticks all the same. A run that begins there runs as asked, halted, unless `set` has written in a non-maskable interrupt, which wakes it, or written the processor as no longer halted.

`step` runs instructions, each to its end and through the response to an interrupt taken there, so a step can land in a handler. A halted processor counts each idle fetch as an instruction.

One request runs at most 1500 frames, or the ticks of 1500 standard frames: half a minute of any machine's time, or a minute of a CPC whose frames do not come. A step runs at most 100000 instructions, under a second. On the machine the server was written on, 1500 of a CPC's frames run in about 6 seconds, well inside the minute a client of the protocol's TypeScript SDK waits for an answer.

## Several machines at once

Each machine runs on a thread of its own, and a request is answered when its machine is done with it. Requests to different machines, sent without waiting for their answers, run at the same time. A long run of one machine holds up nothing asked of another, save a `compare` that names it as `other`.

## Calling a routine

`call` runs a routine the machine holds, as its own `CALL` would. The program counter is pushed where the stack pointer stands, and the call ends when the processor comes back to it with the stack pointer where it was. The machine then stands where it stood, with whatever the routine left in its registers and memory. The values given with a call are written first, as `set` writes them.

A call runs at most 1500 frames, and stops sooner at a condition of `until` or at a `HALT` with interrupts disabled. A processor halted on `HALT` before the call is halted again once the routine returns within it.

The routine is read where the processor reads its address, so beneath a CPC's enabled ROMs a call runs the ROM and not the RAM. A call is refused, and the machine left as it was:

- where the two bytes below SP lie under a CPC's enabled ROM or in a Spectrum's ROM, so that the return address pushed there would not read back;
- inside a chain of prefixes.

Interrupts stay as they stand. A run by frames ends just past the retrace, which on a CPC's firmware and a 48K's comes inside the handler of the frame's interrupt, with IFF1 clear: a routine called there runs with no interrupt unless it enables them itself. A +2 in its menu stands there with IFF1 set.

## Keys

`run` takes keys to hold down from its start to its end, on top of whatever the keyboard holds already, and leaves the keyboard holding what it held before. A stretch of a game played with a direction and fire held is a run with those keys, and the next stretch another run. A CPC's firmware still finds a key down at the end of the run that held it and a frame later, and up a frame after that.

A key goes by the name [the player](https://github.com/tulinmola/colophon-player) prints on it. On a CPC these follow the keys SOFT 968 draws: `SPACE`, `COPY`, `f5` and `(FIRE 2)`. On a Spectrum they follow the legends, `CAPS` and `SYM` among them. A CPC's key may also be given by its firmware number, its line of the matrix times 8 plus its bit, which is the number a game's own code tests.

## Typing

`type` types text as the emulator's command line types it with `--type`: each character's key is held down, with whatever shift it needs, and then let go.

| | A CPC | `spectrum48` | `spectrumplus2` |
| --- | --- | --- | --- |
| Standard frames a key is held | 3 | 3 | 3 |
| Standard frames a key is let go | 3 | 6 | 6 |
| Frames the command line waits before typing | 78 | 128 | 89 |
| Most characters in one request | 250 | 166 | 166 |

The counts are the command line's, measured there. [A CPC's firmware marks a key let go only once two of its scans, a fiftieth of a second apart, have missed it](https://archive.org/details/SOFT968TheAmstrad6128FirmwareManual), and a Spectrum's takes the same key again only once five of its scans have passed. No firmware takes a key before it has started. A 48K's ROM takes none before frame 85, and a +2's menu none before frame 59; once 128 BASIC is chosen, it reads the keyboard 12 frames later, as the command line's documentation measures.

A newline is RETURN or ENTER. On a CPC a tab, an escape and a backspace are TAB, ESC and DEL. On a Spectrum a backspace and an escape are DELETE and BREAK, CAPS SHIFT with 0 and with SPACE, as the command line types its `\b` and `\e`.

A text is ASCII. One holding a character no key types, alone or with a shift, is refused before a key goes down. A key that types no character, or a character outside ASCII such as a CPC's £, is held through `run` instead.

A shift goes down beside its key, so a program that reads the keyboard's matrix itself finds one key more than the character typed; text for such a program is typed in lower case. Keys the keyboard already holds, as `set` writes them, stay held through the typing, where the command line lets every key go.

The keys go down and come up between instructions, a few ticks at most from where the command line puts them. The typing ends at the end of the instruction standing when its frames' ticks have run out, or, as a run does, where a stretch of it ends inside a chain of prefixes.

## BASIC on a Spectrum

A 48K's ROM, and a +2's in 48 BASIC, reads a letter typed where the cursor shows K as a keyword: `p` at the start of a line is PRINT and `j` is LOAD. A +2's 128 BASIC takes its keywords spelt out.

A +2 starts in its menu, which [moves on the cursor keys and chooses on ENTER](https://github.com/tulinmola/colophon-emulator/blob/e2c7278c3ecee3f59b8e43011a8a6e4b02b6fb7c/docs/command-line.en.md). Its cursor down is CAPS SHIFT with 6, so a run holds `CAPS` and `6` for 3 frames, the keys are let go for 6, and ENTER is typed. A run of 18 frames, half as long again as 128 BASIC takes to read the keyboard, comes before anything is typed at it.

What none of this can do is on [the limits](limits.en.md#running).
