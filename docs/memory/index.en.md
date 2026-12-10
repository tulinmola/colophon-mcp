---
title: Memory
description: Addresses and locations, and reading, writing, searching, comparing and disassembling a machine's memory by either.
order: 6
---

A CPC or a +2 holds more memory than its processor can reach at once, and pages it in and out of the processor's 64K as a program asks. So memory has two kinds of name.

## Addresses and locations

An **address** is the processor's: `&C123` reaches whatever is there right now, through a CPC's ROMs and RAM banks, or a +2's bank register.

A **location** is the memory's own: a memory's name and an offset in it, `ram &1C123`. It is always the same byte, whatever is paged in and at whatever address the processor would reach it.

| Machine | Its memories | Its RAM |
| --- | --- | --- |
| `cpc6128` | `ram`, `lower rom`, `upper rom 0`, `upper rom 7` | `ram &0000` to `ram &1FFFF`, block n from n × `&4000` |
| `cpc664` | `ram`, `lower rom`, `upper rom 0`, `upper rom 7` | `ram &0000` to `ram &FFFF` |
| `cpc464` | `ram`, `lower rom`, `upper rom 0` | `ram &0000` to `ram &FFFF` |
| `spectrum48` | `ram`, `rom` | `ram &0000` to `ram &BFFF`, at `&4000` to `&FFFF` |
| `spectrumplus2` | `ram`, `rom 0`, `rom 1` | `ram &0000` to `ram &1FFFF`, bank n from n × `&4000` |

`machine_open` lists a machine's memories, with the last offset of each. A request that names a byte of memory takes either an address or a location, except:

- `call`, which jumps where the processor would, so takes an address;
- `compare`, and a base given to `screen`, which take a location.

## One address, two bytes

At BASIC's prompt, a CPC 6128's address `&C000` reaches the RAM, where the screen is:

```json
{"name": "machine_open", "arguments": {"machine": "cpc6128"}}
```

```json
{"name": "run", "arguments": {"handle": "cpc6128-1", "frames": 78}}
```

```json
{"name": "peek", "arguments": {"handle": "cpc6128-1", "address": "&C000", "length": 4}}
```

```json
{
  "address": "&C000",
  "location": "ram &C000",
  "bytes": "00000000"
}
```

Each 16K of the processor's 64K reaches a 16K block of one of the machine's memories:

![The processor's four 16K blocks of addresses above the machine's 11 blocks of memory: the RAM's eight, the lower ROM, upper ROM 0 and upper ROM 7. At BASIC's prompt, &0000 reaches lower rom &0000, and &4000, &8000 and &C000 reach ram &4000, ram &8000 and ram &C000](addresses-at-the-prompt.svg)

While BASIC runs a line, its ROM, `upper rom 0`, takes the place of the RAM at `&C000`. Type a line, and stop at the first instruction BASIC's ROM runs, by a condition on its locations:

```json
{"name": "type", "arguments": {"handle": "cpc6128-1", "text": "PRINT 1"}}
```

```json
{"name": "run", "arguments": {"handle": "cpc6128-1", "frames": 6, "keys": ["RETURN"], "until": [{"execute": "upper rom 0 &0000", "to": "upper rom 0 &3FFF"}]}}
```

```json
{
  "stopped": "matched",
  "matched": [{"execute": "&C0B2", "location": "upper rom 0 &00B2"}]
}
```

```json
{"name": "peek", "arguments": {"handle": "cpc6128-1", "address": "&C000", "length": 4}}
```

```json
{
  "address": "&C000",
  "location": "upper rom 0 &0000",
  "bytes": "80010200"
}
```

![The same machine stopped inside BASIC: &0000 now reaches ram &0000, and &C000 reaches upper rom 0 &0000](addresses-in-basic.svg)

The address `&C000` now reaches BASIC's ROM. The screen's bytes are still at the location `ram &C000`. A run stops under whatever paging the program left, so read a program's variables by location.

### The memories' names

The names follow the machines' own documentation:

- [SOFT 968](https://archive.org/details/SOFT968TheAmstrad6128FirmwareManual) says "The firmware resides in the lower ROM. The BASIC resides in the upper ROM". It numbers an expansion ROM by its "ROM select address", and numbers a 6128's RAM blocks.
- On a CPC, selecting a ROM number with no ROM fitted gives [ROM 0, BASIC](https://github.com/tulinmola/colophon-emulator/blob/main/docs/cpc/index.en.md#memory).
- The +2's [manual](https://archive.org/details/sinclair-zx-spectrum-plus-2-manual) names "ROM 0 (the editor ROM) or ROM 1 (the BASIC ROM)", and numbers its banks.

## Where an answer gives a location

A match, a counted place or range, and the answer of a `peek` or a `poke` by address give the location beside the address wherever the machine's paging lets that address reach another byte:

| Machine | Where |
| --- | --- |
| `cpc6128` | Anywhere: its RAM configurations can page its second 64K into every 16K of the processor's |
| `cpc664`, `cpc464` | `&0000` to `&3FFF` and `&C000` to `&FFFF`, for reads only: a ROM can answer a read there, never a write |
| `spectrumplus2` | `&0000` to `&3FFF` and `&C000` to `&FFFF`; banks 5 and 2 are always at `&4000` and `&8000` |
| `spectrum48` | Nowhere: it pages nothing |

Where the location is left out, the address always names the same byte. A listing, a search by address, a span captured from an address, and the program counter that a run, a step or a restore answers with give the address only.

## Reading and writing

`peek` reads memory and `poke` writes it, by address or by location:

- **By address**, they reach memory as the processor would. A write under a CPC's ROM goes to the RAM beneath it, and a write into a Spectrum's ROM is lost.
- **By location**, they reach it whatever is paged in: the RAM beneath a CPC's ROMs, a 6128's second 64K, a +2's banks not paged in, and the ROMs the processor cannot see. `poke` refuses a location in a ROM.

A span read by address may run past a 16K boundary into another memory. The answer then gives the location of its first byte only. A span read by location keeps to its memory, and a span that would run past the memory's end is refused.

`peek` reads at most 4096 bytes. From an address, it reads nothing past `&FFFF`. From where SP or PC points, it wraps past `&FFFF` to `&0000`.

## Searching

`find` searches memory for bytes or for text, as `peek` reads it: by address, or in one memory by location. It answers with where they are, by address or by location as you asked, lowest first and at most 256. It also says how many there are in all, and where to search again for the rest. A location given as the end alone searches its memory from its first byte.

In bytes, `??` matches any byte. [An address follows its opcode low byte first](https://www.zilog.com/docs/z80/um0080.pdf), so the 2 bytes of an address find every `CALL`, `JP` and `LD` that names it, and every table that holds it.

Text matches each character on the low 7 bits of a byte, because the Spectrums' and the CPCs' ROMs end many of their words by setting bit 7 of the last byte:

- the 48K ROM does so with its keywords and messages, as [The Complete Spectrum ROM Disassembly](https://github.com/skoolkid/rom/blob/20261111/sources/rom.skool) writes them;
- the 6128's firmware does so with the words of its cassette manager's messages, as [its published source](https://github.com/Bread80/CPC6128-Firmware-Source) writes them.

## Comparing

`compare` lists where a machine's memory differs from a state kept from it, or from the memory of the same name in another machine laid out alike. It compares byte by byte, by location, whatever either machine has paged in. It answers with each stretch of neighbouring bytes that differ, lowest first, with the bytes on both sides.

It compares the RAM, unless given a location in another memory. It lists at most 256 stretches and 2048 bytes, with how many bytes differ in all, and where to compare again for the rest. Two memories of different sizes are compared as far as the smaller reaches.

To find a program's variables, keep a state before a run and compare after it: the answer lists the bytes the run changed. A `write` condition then takes their locations as they are, as [Tasks](../tasks/index.en.md#finding-where-a-program-keeps-a-value) shows. A byte written with the value it already held has not changed, and is not listed.

## Disassembling

`disassemble` lists memory as instructions, at most 256:

- **From an address**, or from where PC or SP points, it reads as the processor would, through the paging and the ROMs.
- **From a location**, it reads that memory as it lies, without paging anything, and stops at the memory's end. A relative jump's target is then an offset in the memory, as the instruction's own location is.

Each instruction comes with its address or location, its bytes and its text. The text is Zilog's mnemonics, with numbers in hexadecimal after `&`, and a relative jump's target worked out.

Undocumented instructions take the names [the player's disassembly](https://github.com/tulinmola/colophon-player/blob/main/docs/debugger/disassembly.en.md) gives them, `ED FF` among them as WinAPE's `BRK`. A chain of `DD` and `FD` prefixes is one instruction, ruled by its last prefix, as `step` runs it.

### A CPC's firmware restarts

Four of a CPC's firmware restarts take an address from the 2 bytes after them:

| Restart | Name |
| --- | --- |
| `RST &08` | LOW JUMP |
| `RST &10` | SIDE CALL |
| `RST &18` | FAR CALL |
| `RST &28` | FIRM JUMP |

The listing shows those 2 bytes with the restart, as the word they hold, as [SOFT 968](https://archive.org/details/SOFT968TheAmstrad6128FirmwareManual) writes a FAR CALL's. It then reads on after the word:

```json
{"name": "disassemble", "arguments": {"handle": "cpc6128-1", "address": "&BB00", "instructions": 2}}
```

```json
{
  "instructions": [
    {"address": "&BB00", "bytes": "CF", "text": "RST &08"},
    {"address": "&BB01", "bytes": "5C9B", "text": "DEFW &9B5C"},
    {"address": "&BB03", "bytes": "CF", "text": "RST &08"},
    {"address": "&BB04", "bytes": "989B", "text": "DEFW &9B98"}
  ]
}
```

The two instructions asked for came with their words, which do not count among the instructions. A restart and its word are listed together or not at all.

The word is listed only while the restart's first 3 bytes match the lower ROM's. A listing by address reads them as the processor does. A listing by location reads them where the first 64K holds them, at `&0008` and the others, except in the lower ROM itself. A program that disables the ROM may put a restart of its own there, as Aliens makes `RST &28` its key test, and its restart is listed alone.

### Firmware names

On a CPC, an instruction that jumps to or calls an entry of the firmware's jumpblocks carries the entry's name, as SOFT 968 lists it: `CALL &BB18` is KM WAIT KEY. The jumpblocks named are:

- the main jumpblock, from `&BB00`;
- the high kernel's, from `&B900`;
- the indirections, from `&BDCD`.

A name is given only where the machine's firmware has the entry. A cpc464's firmware, V1.0, has none of the main jumpblock's entries from KM SET LOCKS on, and neither KL SCAN NEEDED nor KM SCAN KEYS. A cpc664's, V1.1, has no KL BANK SWITCH.

The name goes with the address, whatever the memory there holds, because a program patches an entry to take it over, as AMSDOS takes over the cassette's entries.

What the memory tools cannot do is on [the limits](../limits.en.md#memory).
