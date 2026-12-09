---
title: Memory
description: Addresses and locations, and reading, writing, searching, comparing and disassembling a machine's memory by either.
order: 6
---

A CPC or a +2 holds more memory than its processor can name at once, and pages it in and out of the processor's 64K as a program asks. So memory is named two ways.

## Addresses and locations

An **address** is the processor's: `&C123` reaches whatever stands there as the machine stands, through a CPC's banking and its enabled ROMs, or a +2's bank register.

A **location** is the memory's own: its name and an offset in it, `ram &1C123`. It is one byte, whatever is paged in and at whatever address the processor would reach it.

| Machine | Its memories | Its RAM |
| --- | --- | --- |
| `cpc6128` | `ram`, `lower rom`, `upper rom 0`, `upper rom 7` | `ram &0000` to `ram &1FFFF`, block n from n × `&4000` |
| `cpc664` | `ram`, `lower rom`, `upper rom 0`, `upper rom 7` | `ram &0000` to `ram &FFFF` |
| `cpc464` | `ram`, `lower rom`, `upper rom 0` | `ram &0000` to `ram &FFFF` |
| `spectrum48` | `ram`, `rom` | `ram &0000` to `ram &BFFF`, at `&4000` to `&FFFF` |
| `spectrumplus2` | `ram`, `rom 0`, `rom 1` | `ram &0000` to `ram &1FFFF`, bank n from n × `&4000` |

`machine_open` lists them with the last offset each holds. The names are the machines' own documentation's. [SOFT 968](https://archive.org/details/SOFT968TheAmstrad6128FirmwareManual) says "The firmware resides in the lower ROM. The BASIC resides in the upper ROM", numbers an expansion ROM by its "ROM select address", and numbers a 6128's blocks. A number selected with no ROM fitted is answered by [ROM 0, BASIC](https://github.com/tulinmola/colophon-emulator/blob/main/docs/cpc/index.en.md#memory). The +2's [manual](https://archive.org/details/sinclair-zx-spectrum-plus-2-manual) names "ROM 0 (the editor ROM) or ROM 1 (the BASIC ROM)" and numbers its banks.

Wherever a request names a byte of memory it takes either, save three. `call` jumps where the processor would, so it takes an address alone. `compare` and a base given to `screen` read by location alone.

```json
{"name": "machine_open", "arguments": {"machine": "cpc6128"}}
```

```json
{"name": "run", "arguments": {"handle": "cpc6128-1", "frames": 78}}
```

```json
{"name": "peek", "arguments": {"handle": "cpc6128-1", "address": "&0038", "length": 3}}
```

```json
{"address": "&0038", "location": "lower rom &0038", "bytes": "C341B9"}
```

```json
{"name": "peek", "arguments": {"handle": "cpc6128-1", "address": "ram &0038", "length": 3}}
```

```json
{"location": "ram &0038", "bytes": "C341B9"}
```

At BASIC's prompt the lower ROM is enabled, so the address reads the firmware. The RAM beneath it holds the copy the firmware makes of its interrupt entry.

## Where an answer gives a location

A match, a place or a range counted, and what `peek` and `poke` answer from an address, give the location beside the address wherever the machine's paging lets that address reach another byte:

| Machine | Where |
| --- | --- |
| `cpc6128` | Anywhere: its RAM configurations page its second 64K into every quarter |
| `cpc664`, `cpc464` | `&0000` to `&3FFF` and `&C000` to `&FFFF`, for a read alone: a ROM may answer a read there, never a write |
| `spectrumplus2` | `&0000` to `&3FFF` and `&C000` to `&FFFF`; banks 5 and 2 stand at `&4000` and `&8000` for good |
| `spectrum48` | Nowhere: it pages nothing |

Where the location is left out, the address names one byte for good. A listing, a search, a span captured from an address, and the program counter a run, a step or a restore answers, give the address alone.

## Reading and writing

`peek` and `poke` reach memory by either. By address they reach it as the processor would: a write under a CPC's ROM lands in the RAM beneath it, and a write into a Spectrum's ROM lands nowhere. By location they reach it whatever is paged in: the RAM beneath a CPC's ROMs, a 6128's second 64K, a +2's banks not paged in, and the ROMs the processor cannot see. `poke` refuses a location in a ROM.

A run stops under whatever paging the program left. A 6128 game that keeps its sprites in the second 64K may leave a block of it over its own variables, so a program's variables are read by location.

A span read by address may run past the next 16K boundary into another memory, and the answer gives the location of its first byte alone. A span read by location keeps to its own memory, and one that would run past its end is refused. `peek` reads at most 4096 bytes, nothing past `&FFFF` from an address given, and on past it to `&0000` from where SP or PC points.

## Searching

`find` searches memory as `peek` reads it, by address or in one memory by location, for bytes or for text. It answers where they lie, by address or by location as it was asked, lowest first, 256 at most, with how many there are in all and where to search again for the rest. A location given as the end alone searches its memory from its first byte.

Its bytes take `??` for any byte. Since [an address follows its opcode low byte first](https://www.zilog.com/docs/z80/um0080.pdf), the two bytes of an address find every `CALL`, `JP` and `LD` that names it, and every table that holds it.

Its text matches each character on the low seven bits of a byte, because the Spectrums' and the CPCs' ROMs end many of their words by setting bit 7 of the last byte. The 48K ROM does so with its keywords and messages, as [The Complete Spectrum ROM Disassembly](https://github.com/skoolkid/rom/blob/20261111/sources/rom.skool) writes them, and the 6128's firmware with the words of its cassette manager's messages, as [its listing](https://github.com/Bread80/CPC6128-Firmware-Source) writes them.

## Comparing

`compare` sets a machine's memory beside a state kept from it, or beside the memory of the same name in another machine laid out alike. It compares byte by byte and by location, whatever either has paged in, and answers where they differ: each run of neighbouring bytes that differ, lowest first, with the bytes on both sides.

It compares the RAM unless given a location in another memory. It lists at most 256 runs and 2048 bytes, with how many bytes differ in all and where to compare again for the rest. Two memories of different sizes are compared as far as the smaller reaches.

A state kept before a run, compared after it, gives the bytes the run changed. That narrows the search for a program's variables to those, whose locations a `write` condition then takes as they are, as [Tasks](tasks.en.md) shows. A byte written with the value it held changes nothing and is not listed.

## Disassembling

`disassemble` reads memory as the instructions the processor would run, from an address, or from where PC or SP points, through the paging and the ROMs. Given a location, it reads that memory as it lies, without paging anything, and ends with the memory: a relative jump's target is then counted in the memory, as the instruction's own location is. A listing gives at most 256 instructions.

Each instruction comes with its address or location, its bytes, and its text. The text is Zilog's mnemonics, with numbers in hexadecimal after `&` and a relative jump's target worked out. Undocumented instructions take the names [the player's disassembly](https://github.com/tulinmola/colophon-player/blob/main/docs/debugger/disassembly.en.md) gives them, `ED FF` among them as WinAPE's `BRK`. A chain of `DD` and `FD` prefixes is one instruction, ruled by its last prefix, as `step` runs it.

### A CPC's firmware restarts

Four of a CPC's firmware restarts take the address after them: LOW JUMP (`RST &08`), SIDE CALL (`RST &10`), FAR CALL (`RST &18`) and FIRM JUMP (`RST &28`). The two bytes after one are listed with it as the word they hold, as [SOFT 968](https://archive.org/details/SOFT968TheAmstrad6128FirmwareManual) writes a FAR CALL's, and the listing reads on after the word. A restart and its word are listed together or not at all, and the word is not counted among the instructions asked for.

```json
{"name": "disassemble", "arguments": {"handle": "cpc6128-1", "address": "&BB00", "instructions": 2}}
```

```json
{"instructions": [{"address": "&BB00", "bytes": "CF", "text": "RST &08"}, {"address": "&BB01", "bytes": "5C9B", "text": "DEFW &9B5C"}, {"address": "&BB03", "bytes": "CF", "text": "RST &08"}, {"address": "&BB04", "bytes": "989B", "text": "DEFW &9B98"}]}
```

The word is listed only while the restart's first three bytes match the lower ROM's: as the processor reads them for a listing by address, or as the first 64K holds them at `&0008` and its like for one by location, save in the lower ROM itself. A program that disables the ROM may put a restart of its own there, as Aliens makes `RST &28` its key test, and its restart is listed alone.

### Firmware names

On a CPC, an instruction that jumps or calls to an entry of the firmware's jumpblocks carries the entry's name as SOFT 968 lists it: KM WAIT KEY for `CALL &BB18`. The jumpblocks named are the main one from `&BB00`, the high kernel's from `&B900` and the indirections from `&BDCD`.

A name is given only where the machine's firmware has the entry. A cpc464's firmware, V1.0, has none of the main jumpblock's from KM SET LOCKS on, nor KL SCAN NEEDED or KM SCAN KEYS, and a cpc664's, V1.1, has no KL BANK SWITCH. The name belongs to the address and is given whatever the memory there holds, because a program patches an entry to take it over, as AMSDOS takes over the cassette's.

What memory tools cannot do is on [the limits](limits.en.md#memory).
