---
title: Tasks
description: Worked examples of what an agent asks the server, request by request, with what the server answers.
order: 2
---

Each example below is what a client sends as a `tools/call`: the tool's `name` and its `arguments`. Each answer follows its request, with fields left out where they add nothing and a list that ends in `…` showing some of its elements, in order, and the requests run in order on one server, so each builds on the last.

## Reaching BASIC

A machine powers on as the real one does, and its firmware takes a while to start. The emulator's command line waits 78 frames before it types at a CPC.

```json
{"name": "machine_open", "arguments": {"machine": "cpc6128"}}
```

```json
{"handle": "cpc6128-1", "machine": "cpc6128", "tick": 0}
```

```json
{"name": "run", "arguments": {"handle": "cpc6128-1", "frames": 78}}
```

```json
{"ticks": 6141805, "frames": 78, "tick": 6141805, "pc": "&B941", "stopped": "frames"}
```

## Seeing which code runs

A count by range over a stretch says which code ran, in stretches of neighbouring instructions, and how often. One frame of a 6128 waiting at BASIC's prompt runs twenty-one stretches of code:

```json
{"name": "run", "arguments": {"handle": "cpc6128-1", "frames": 1, "count": [{"execute": "&0000", "to": "&FFFF"}], "count_by": "range"}}
```

```json
{
  "ranges": [
    {"execute": "&0038", "to": "&0038", "location": "lower rom &0038", "places": 1, "count": 6},
    {"execute": "&00B1", "to": "&00E1", "location": "lower rom &00B1", "places": 26, "count": 106},
    {"execute": "&B941", "to": "&B977", "location": "ram &B941", "places": 38, "count": 166},
    "…"
  ],
  "ranges_counted": 21
}
```

The firmware's interrupt entry at `&0038` ran six times, once for each of the frame's interrupts, and the rest of what ran is the firmware's, most of it in the lower ROM.

## Reading what a program prints

A CPC program that prints through the firmware calls TXT OUTPUT, at `&BB5A`, with the character in A. A gathering on that address, capturing A, reads the text as it is printed.

`type` takes no conditions, so the text is typed without its RETURN, and RETURN is then held through a run that gathers:

```json
{"name": "type", "arguments": {"handle": "cpc6128-1", "text": "PRINT \"HELLO\""}}
```

```json
{"name": "run", "arguments": {"handle": "cpc6128-1", "frames": 6, "keys": ["RETURN"], "gather": [{"execute": "&BB5A", "capture": {"values": ["cpu.a"]}}]}}
```

```json
{
  "gathered": [
    {"captured": {"values": {"cpu.a": 13}}},
    {"captured": {"values": {"cpu.a": 10}}},
    {"captured": {"values": {"cpu.a": 72}}},
    {"captured": {"values": {"cpu.a": 69}}},
    {"captured": {"values": {"cpu.a": 76}}},
    {"captured": {"values": {"cpu.a": 76}}},
    {"captured": {"values": {"cpu.a": 79}}},
    {"captured": {"values": {"cpu.a": 13}}},
    {"captured": {"values": {"cpu.a": 10}}},
    {"captured": {"values": {"cpu.a": 82}}},
    {"captured": {"values": {"cpu.a": 101}}},
    {"captured": {"values": {"cpu.a": 97}}},
    {"captured": {"values": {"cpu.a": 100}}},
    {"captured": {"values": {"cpu.a": 121}}},
    {"captured": {"values": {"cpu.a": 13}}},
    {"captured": {"values": {"cpu.a": 10}}}
  ]
}
```

That is a new line, `HELLO`, a new line, `Ready`, and a new line.

A 48K prints through PRINT-A-2, at `&15F2` in its ROM. On a 48K, which pages nothing, the address alone would do; the condition names it by its location, `rom &15F2`, which on a +2 is `rom 1 &15F2`. A second machine stands beside the first, with a handle of its own:

```json
{"name": "machine_open", "arguments": {"machine": "spectrum48"}}
```

```json
{"handle": "spectrum48-2", "machine": "spectrum48"}
```

```json
{"name": "run", "arguments": {"handle": "spectrum48-2", "frames": 128}}
```

```json
{"name": "type", "arguments": {"handle": "spectrum48-2", "text": "p2+2"}}
```

```json
{"name": "run", "arguments": {"handle": "spectrum48-2", "frames": 6, "keys": ["ENTER"], "gather": [{"execute": "rom &15F2", "capture": {"values": ["cpu.a"]}}]}}
```

```json
{
  "gathered": [
    {"execute": "&15F2", "captured": {"values": {"cpu.a": 52}}},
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

`p` at the start of a line is PRINT on a 48K, and the answer is `4`, a new line, then the report `0 OK, 0:1`.

## Finding where a program keeps a value

A value a program keeps is found by changing it and comparing memory before and after. Here the program is BASIC and the value is `a%`:

```json
{"name": "type", "arguments": {"handle": "cpc6128-1", "text": "a%=5\n"}}
```

```json
{"name": "state_keep", "arguments": {"handle": "cpc6128-1"}}
```

```json
{"handle": "cpc6128-1", "state": "state-1"}
```

```json
{"name": "type", "arguments": {"handle": "cpc6128-1", "text": "a%=6\n"}}
```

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
  "count": 155
}
```

Of the 155 bytes that differ, most of them the screen's, these four went from 5 to 6. A `write` condition on the first, from the state kept, stops at the instruction that writes it:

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
{"stopped": "matched", "matched": [{"write": "&0176", "location": "ram &0176", "value": "&06", "pc": "&FF8E", "pc_location": "upper rom 0 &3F8E"}]}
```

```json
{"name": "disassemble", "arguments": {"handle": "cpc6128-1", "address": "cpu.pc", "instructions": 1}}
```

```json
{"instructions": [{"address": "&FF8E", "bytes": "EDB0", "text": "LDIR"}]}
```

BASIC copies the value in with an `LDIR` in its own ROM, `upper rom 0`, which stands at `&C000` while it runs.

## Making it again

`journal` lists the requests that changed a machine, so a client can make the same requests again and reach the same place, as [States and findings](findings.en.md#the-journal) shows.
