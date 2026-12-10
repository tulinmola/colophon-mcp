---
title: Running
description: How a machine moves, by frames, ticks or instructions, through a routine of its own and at its keyboard, and how far one request takes it.
order: 4
---

A machine stands still between requests. Only `run`, `step`, `call` and `type` move it, and each says how far it went.

## Ticks and frames

A tick is one cycle of the machine's clock:

| Machine | Clock | Standard frame |
| --- | --- | --- |
| A CPC | 4MHz | 79872 ticks |
| `spectrum48` | 3.5MHz | 69888 ticks |
| `spectrumplus2` | 3.546895MHz | 70908 ticks |

A frame is one picture on the monitor. It ends at the retrace, when the beam returns to the top-left corner. `run` takes either `frames` or `ticks`:

- **By frames**, a run ends just past a retrace, so it leaves a whole picture on the monitor.
- **By ticks**, a run ends after that many ticks, wherever the beam is. The emulator's command line counts its frames this way, in standard frames.

Every request that moves a machine answers with the ticks it ran, the frames it completed, and `tick`, the machine's count since it was opened:

```json
{"name": "machine_open", "arguments": {"machine": "cpc6128"}}
```

```json
{"name": "run", "arguments": {"handle": "cpc6128-1", "frames": 78}}
```

```json
{
  "ticks": 6141805,
  "frames": 78,
  "settled": true,
  "tick": 6141805,
  "pc": "&B941",
  "stopped": "frames"
}
```

`pc` is the address of the next instruction. `settled` is `false` only when the run ended partway through a chain of prefixes, described under [Details](#details).

78 frames took fewer ticks than 78 standard frames. A CPC's 6845 powers on with its registers at 0, and the firmware programs it during the first frame, so the first two frames are short: 1305 and 70227 ticks.

The same requests on the same machine, with the same files and the same build, give the same answers. `tick` starts at 0 when a machine is opened, from power-on or from a snapshot. A machine opened from a state file starts at the state's tick. `state_restore` sets it back to the tick the state was kept at.

## How far one request goes

A run ends between instructions, a few ticks past what was asked if the last instruction runs on.

| Request | Limit |
| --- | --- |
| `run`, `call`, `type` | 1500 frames, or the ticks of 1500 standard frames |
| `step` | 100000 instructions |

1500 frames is half a minute of the machine's time. A run by frames is also limited to twice a standard frame's ticks for each frame asked, because a CPC's frame lasts as long as its 6845 is programmed for, and may never come. So a CPC whose frames do not come stops after a minute of its time.

On the computer the server was written on, 1500 of a CPC's frames run in about 6 seconds. That is well inside the minute that a client built on the protocol's TypeScript SDK waits for an answer. 100000 steps take under a second.

## Stepping

`step` runs whole instructions. If an interrupt is taken at the end of one, the step also runs the processor's response to it, so a step can end inside an interrupt handler. While the processor is halted, each idle fetch counts as an instruction.

## Keys

`run` takes `keys` to hold down from the start of the run to its end. They are added to any keys already down, and the keyboard returns to its earlier state after the run. To play a stretch of a game with a direction and fire held, run with those keys; for the next stretch, run again with other keys.

A CPC's firmware still finds a key down at the end of the run that held it, and one frame later. It finds it released the frame after that.

Keys go by the names [the debugger](https://github.com/tulinmola/colophon-debugger) prints on them:

- **On a CPC**, the keys SOFT 968 draws: `SPACE`, `COPY`, `f5`, `(FIRE 2)`. A key can also be given by its firmware number, its line of the matrix times 8 plus its bit. That is the number a game's own code tests.
- **On a Spectrum**, the keys' legends, `CAPS` and `SYM` among them.

## Typing

`type` types text one character at a time. For each character, the server presses its key, with whatever shift it needs, and then releases it. It keeps the pace of the emulator's command line typing with `--type`.

| | A CPC | `spectrum48` | `spectrumplus2` |
| --- | --- | --- | --- |
| Standard frames a key is pressed | 3 | 3 | 3 |
| Standard frames a key is released | 3 | 6 | 6 |
| Frames to wait after opening, before typing | 78 | 128 | 89 |
| Most characters in one request | 250 | 166 | 166 |

The frames are the command line's, measured there. The firmware sets the pace:

- [A CPC's firmware marks a key released only once two of its scans, a fiftieth of a second apart, have missed it](https://archive.org/details/SOFT968TheAmstrad6128FirmwareManual).
- A Spectrum's firmware takes the same key again only once five of its scans have passed.
- No firmware reads a key before it has started. A 48K's ROM reads none before frame 85, and a +2's menu none before frame 59. Once 128 BASIC is chosen, it reads the keyboard 12 frames later, as the command line's documentation measures.

### Characters and keys

A newline is RETURN on a CPC and ENTER on a Spectrum. The other control characters:

| Character | A CPC | A Spectrum |
| --- | --- | --- |
| Tab | TAB | No key: refused |
| Escape | ESC | BREAK: CAPS SHIFT with SPACE |
| Backspace | DEL | DELETE: CAPS SHIFT with 0 |

The Spectrum's two are typed as the command line types `\e` and `\b`.

Text is ASCII. Text with a character that no key types, alone or with a shift, is refused before any key goes down. For a key that types no character, or a character outside ASCII such as a CPC's £, hold the key through `run` instead.

## Calling a routine

`call` runs a routine the machine holds, as the machine's own `CALL` instruction would. It pushes the program counter at the stack pointer and jumps to the routine. The call ends when the processor returns to the pushed address with the stack pointer back where it was. The machine is then where it was, with whatever the routine left in its registers and memory.

`values` given with a call are written first, as `set` writes them. A call runs at most 1500 frames, and stops sooner at a condition of `until`, or at a `HALT` with interrupts disabled.

The routine is read where the processor reads its address. So where a CPC's ROM is enabled, a call runs the ROM, not the RAM beneath it. A call is refused, with the machine left as it was:

- where the 2 bytes below the stack pointer are under a CPC's enabled ROM or in a Spectrum's ROM, because the pushed return address would not read back;
- inside a chain of prefixes, described below.

A call leaves interrupts as they are. A run by frames ends inside the frame interrupt's handler on a CPC's firmware and on a 48K, with interrupts disabled. So a routine called there runs without interrupts unless it enables them itself. A +2 in its menu has interrupts enabled there.

If the processor was halted on a `HALT` before the call, it is halted again once the routine returns within the call.

## Several machines at once

Each machine runs independently, and a request is answered when its machine is done with it. Requests to different machines, sent without waiting for their answers, run at the same time. A long run of one machine holds up nothing sent to another, except a `compare` that names the running machine as `other`.

## BASIC on a Spectrum

On a 48K, and on a +2 in 48 BASIC, a letter typed while the cursor shows K types a whole keyword. At the start of a line, `p` types PRINT and `j` types LOAD. A +2's 128 BASIC takes keywords spelt out.

A +2 starts in its menu, which [moves on the cursor keys and chooses on ENTER](https://github.com/tulinmola/colophon-emulator/blob/e2c7278c3ecee3f59b8e43011a8a6e4b02b6fb7c/docs/command-line.en.md). To choose 128 BASIC:

1. Run 89 frames, while the menu starts.
2. Run 3 frames with `keys` `CAPS` and `6`, the cursor down, then 6 frames with no keys.
3. Type `\n`, which presses ENTER.
4. Run 18 frames, half as long again as 128 BASIC takes to read the keyboard, before typing at it.

## Details

**Chains of prefixes.** A chain of `DD` and `FD` prefix bytes is not an instruction until it ends. A run that ends inside one answers `"settled": false`. So does typing: if the ticks for one key run out inside a chain, the typing ends there, and the rest of the text is not typed.

**A `HALT` with interrupts disabled.** A run stops there, answering `"stopped": "halted"`, because nothing can wake the processor: interrupts are disabled and no machine here raises a non-maskable interrupt. A run that starts there runs as asked, still halted, unless `set` has written a non-maskable interrupt, which wakes it, or written the processor as no longer halted. Typing does not stop there, and takes its ticks all the same.

**Shifts.** A shift goes down beside its key, so a program that reads the keyboard's matrix itself finds one key more than the character typed. For such a program, type in lower case.

**Keys already down.** Keys that `set` wrote as down stay down through the typing. The command line instead releases every key.

**When keys change.** Keys go down and come up between instructions, a few ticks at most from where the command line puts them. Typing ends at the end of the instruction running when its frames' ticks run out.

What none of this can do is on [the limits](limits.en.md#running).
