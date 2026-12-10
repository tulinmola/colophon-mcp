---
title: Tasks
description: Worked examples of what an agent asks the server, request by request, with what the server answers.
order: 2
---

Each example below is a request, as your agent sends it in a `tools/call`, followed by the server's answer. The requests run in order on one server, so each builds on the ones before it.

An answer shown here leaves out the fields that add nothing to the example. A list that ends in `…` shows only some of its elements, in order.

## Reaching BASIC

A machine powers on as the real one does, and its firmware takes a while to start. Wait 78 frames, about 1.5 seconds of the machine's time, before typing at a CPC. [Typing](../running.en.md#typing) gives each machine's wait.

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

```json
{"name": "run", "arguments": {"handle": "cpc6128-1", "frames": 78}}
```

```json
{
  "ticks": 6141805,
  "frames": 78,
  "tick": 6141805,
  "pc": "&B941",
  "stopped": "frames"
}
```

## Loading a game

A game comes as a disc image, a tape image or a snapshot. You give it to the machine as a file, by its path on the computer the server runs on.

**From a snapshot**, give `machine_open` the file as `snapshot`. The machine starts where the snapshot was taken.

**From a disc**, on a 664 or a 6128:

1. Reach BASIC, as above.
2. Put the disc in with `disc_insert`.
3. Type `CAT\n`, run about 150 frames, and read the disc's files with `monitor`.
4. Type `RUN"`, the game's name and `\n`.
5. Run the machine while the game loads, and look with `monitor`.

**From a tape**, on a CPC:

1. Reach BASIC. On a 664 or a 6128, type `|TAPE\n`, so that the firmware reads the tape.
2. Put the tape in with `tape_insert`.
3. Type `RUN"\n`. The firmware asks you to press PLAY and then any key: type a space.
4. Run the machine while the game loads. A tape takes minutes, so this is several runs of up to 1500 frames.

**From a tape**, on a 48K:

1. Reach BASIC: run 128 frames.
2. Put the tape in with `tape_insert`. A Spectrum's tape plays from the moment it goes in, as [Tapes](../machines.en.md#tapes) explains, so go straight on.
3. Type `j""\n`, which is `LOAD ""`.
4. Run the machine while the game loads.

## Seeing which code runs

A count by range shows which code ran, as stretches of neighbouring instructions, and how often. Count every instruction for one frame of a 6128 waiting at BASIC's prompt:

```json
{"name": "run", "arguments": {"handle": "cpc6128-1", "frames": 1, "count": [{"execute": "&0000", "to": "&FFFF"}], "count_by": "range"}}
```

```json
{
  "ranges": [
    {"execute": "&0038", "to": "&0038", "location": "lower rom &0038", "places": 1, "count": 6},
    {"execute": "&00B1", "to": "&00E1", "location": "lower rom &00B1", "places": 26, "count": 106},
    {"execute": "&00E8", "to": "&00FD", "location": "lower rom &00E8", "places": 11, "count": 11},
    "…"
  ],
  "ranges_counted": 21
}
```

Each range gives its first and last address, `places`, the number of different instructions in it that ran, and `count`, the times they ran in all. `ranges_counted` is how many ranges there are.

![A bar for each of the 21 ranges, in address order, as long as the number of instructions run there: 19 in the lower ROM, from &0038 to &20D7, and two in RAM, at &B941 and &BDF4. The longest is &1BC5 to &1BD9, with 2494](ranges.svg)

The firmware's interrupt entry at `&0038` ran six times, once for each of the frame's interrupts. Nearly all the rest ran in the firmware's lower ROM.

## Reading what a program prints

A 48K prints each character through PRINT-A-2, at `&15F2` in its ROM, with the character in register A. A gathering at that address that captures A reads the text as it is printed. [Conditions](../conditions/index.en.md#an-example) does the same on a CPC, through TXT OUTPUT.

Open a 48K beside the CPC. It gets a handle of its own:

```json
{"name": "machine_open", "arguments": {"machine": "spectrum48"}}
```

```json
{
  "handle": "spectrum48-2",
  "machine": "spectrum48"
}
```

```json
{"name": "run", "arguments": {"handle": "spectrum48-2", "frames": 128}}
```

On a 48K, `p` at the start of a line is PRINT. Type the line without its ENTER, because `type` takes no conditions, then hold ENTER through a run that gathers:

```json
{"name": "type", "arguments": {"handle": "spectrum48-2", "text": "p2+2"}}
```

```json
{"name": "run", "arguments": {"handle": "spectrum48-2", "frames": 6, "keys": ["ENTER"], "gather": [{"execute": "rom &15F2", "capture": {"values": ["cpu.a"]}}]}}
```

```json
{
  "gathered": [
    {"captured": {"values": {"cpu.a": 52}}},
    {"captured": {"values": {"cpu.a": 13}}},
    {"captured": {"values": {"cpu.a": 48}}},
    {"captured": {"values": {"cpu.a": 32}}},
    {"captured": {"values": {"cpu.a": 79}}},
    {"captured": {"values": {"cpu.a": 75}}},
    {"captured": {"values": {"cpu.a": 44}}},
    {"captured": {"values": {"cpu.a": 32}}},
    {"captured": {"values": {"cpu.a": 48}}},
    {"captured": {"values": {"cpu.a": 58}}},
    {"captured": {"values": {"cpu.a": 49}}}
  ]
}
```

The characters are `4`, a new line, then the report `0 OK, 0:1`.

The condition names the routine by its location, `rom &15F2`. A 48K pages nothing, so the address `&15F2` alone would do as well. On a +2 the same routine is at `rom 1 &15F2`.

## Finding where a program keeps a value

To find where a program keeps a value, change the value and compare memory before and after. Here the program is BASIC, and the value is the variable `a%`. Set it to 5, keep a state, and set it to 6:

```json
{"name": "type", "arguments": {"handle": "cpc6128-1", "text": "a%=5\n"}}
```

```json
{"name": "state_keep", "arguments": {"handle": "cpc6128-1"}}
```

```json
{
  "handle": "cpc6128-1",
  "state": "state-1"
}
```

```json
{"name": "type", "arguments": {"handle": "cpc6128-1", "text": "a%=6\n"}}
```

Compare memory with the state:

```json
{"name": "compare", "arguments": {"handle": "cpc6128-1", "state": "state-1"}}
```

```json
{
  "differences": [
    {"location": "ram &0176", "bytes": "06", "against": "05"},
    {"location": "ram &AE2D", "bytes": "06", "against": "05"},
    {"location": "ram &AE3A", "bytes": "06", "against": "05"},
    {"location": "ram &B0A0", "bytes": "06", "against": "05"},
    "…"
  ],
  "count": 149
}
```

149 bytes differ, most of them the screen's. These four went from 5 to 6. Go back to the state, type the line again, and stop at the instruction that writes the first of them:

```json
{"name": "state_restore", "arguments": {"handle": "cpc6128-1", "state": "state-1"}}
```

```json
{"name": "type", "arguments": {"handle": "cpc6128-1", "text": "a%=6"}}
```

```json
{"name": "run", "arguments": {"handle": "cpc6128-1", "frames": 6, "keys": ["RETURN"], "until": [{"write": "ram &0176"}]}}
```

```json
{
  "stopped": "matched",
  "matched": [
    {"write": "&0176", "location": "ram &0176", "value": "&06", "pc": "&FF8E", "pc_location": "upper rom 0 &3F8E"}
  ]
}
```

Disassemble the instruction where the processor stopped, at `pc`:

```json
{"name": "disassemble", "arguments": {"handle": "cpc6128-1", "address": "cpu.pc", "instructions": 1}}
```

```json
{
  "instructions": [
    {"address": "&FF8E", "bytes": "EDB0", "text": "LDIR"}
  ]
}
```

BASIC copies the value in with an `LDIR` in its own ROM, `upper rom 0`, which is at `&C000` while BASIC runs.

## Making it again

`journal` lists the requests that changed a machine. Make the same requests again, and you reach the same place, as [States and findings](../findings/index.en.md#the-journal) shows.
