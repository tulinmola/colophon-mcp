---
title: Conditions
description: Telling a run where to stop and what to watch on the way, by instruction, memory, port and chip register, and gathering or counting what it sees, into the answer or into a file.
order: 5
---

A run can be told where to stop and what to watch for on the way, and a condition says either in the same words. `run` and `call` take three lists of conditions:

| List | What it does with a match | Most in one answer |
| --- | --- | --- |
| `until` | Stops the run at the first | Those of the instruction it stopped after, and of the one at `pc` |
| `gather` | Lists each, with what it found | 128, or 32 where a condition captures |
| `count` | Counts them by the place they matched | 256 places, or the first 256 ranges |

Each list holds at most 16 conditions. [Tasks](tasks.en.md) shows each at work.

## The kinds

| Condition | Matches | A stop leaves the machine |
| --- | --- | --- |
| `{"execute": address}` | An instruction about to begin there | Before it, unrun |
| `{"read": address}` | A byte read there as data | At the end of the instruction |
| `{"write": address}` | A byte written there | At the end of the instruction |
| `{"in": port, "mask": bits}` | A port read | At the end of the instruction |
| `{"out": port, "mask": bits}` | A port written | At the end of the instruction |
| `{"psg": register}` | A register of a CPC's or a +2's PSG written | At the end of the instruction |
| `{"crtc": register}` | A register of a CPC's 6845 written | At the end of the instruction |

A condition may add more:

- `to`, the last address, location or register of a range: all but `in` and `out`.
- `value`, and `value_to` for a range, the bytes it matches: all but `execute` and `in`.
- `changes`, a write that changes what it writes: `write`, `psg` and `crtc`.
- `when`, bytes memory must hold as it matches: any.
- `capture`, what to read from the machine at each match: any in `until` and `gather`.

## Addresses and locations

An instruction, a read or a write may be named by its location instead of its address, as [Memory](memory.en.md) explains. The condition then matches its byte at whatever address the processor reaches it, and nothing else that address reaches.

On a CPC, `&0038` is the firmware's while the lower ROM is enabled and the RAM's while it is not, and `lower rom &0038` is the firmware's alone. On a +2, `ram &1C123` matches a write to bank 7 while it is paged in at `&C000`, and no write to `&C123` while another bank stands there. A range of locations keeps to one memory.

## Ports

A port is matched on the address lines its device decodes, which the mask names, because a CPC's chips each answer a few lines of the address and not one number. `{"out": "&FE", "mask": "&01"}` is a Spectrum's ULA port, whose bit 4 is [the speaker](https://worldofspectrum.org/faq/reference/48kreference.htm).

A port read gives the byte the processor took. On a CPC that byte can change over the ticks an `IN` holds the read, and the match gives the one the processor took in the end; on a Spectrum the ULA gives it on the tick the processor takes it.

## The PSG

A `psg` condition names a register by its number, 0 to 15, as SOFT 968 numbers them, and its matches give the byte the chip was given. A register narrower than 8 bits keeps only its low bits.

A CPC's processor reaches its PSG through the PPI, [port A carrying the data and the top two bits of port C the function](https://github.com/tulinmola/colophon-emulator/blob/main/docs/cpc/sound.en.md#the-8255). The emulator runs the chip at each access to the PPI, so each access that leaves port C giving WRITE to a selected chip is a write and a match. An `IN` from the PPI and the PPI's bit set and reset are among them, often writing the same byte to the same register again.

A register address above 15 [selects no register](https://github.com/tulinmola/colophon-emulator/blob/main/docs/cpc/sound.en.md#an-address-above-15), and the chip powers on unselected. A `psg` condition matches nothing until a byte from 0 to 15 selects a register.

A +2's processor reaches its PSG on its own bus: [`&FFFD` selects a register and `&BFFD` writes it](https://github.com/tulinmola/colophon-emulator/blob/e2c7278c3ecee3f59b8e43011a8a6e4b02b6fb7c/src/spectrum.h). A 48K has no PSG.

## The 6845

A CPC's 6845 answers an I/O request with A14 low, [its registers selected through `&BCxx` and written through `&BDxx`](https://web.archive.org/web/20220626145908id_/https://cpctech.cpcwiki.de/docs/crtcnew.html). It takes its direction from the port's address and [not from the processor's RD and WR](https://shaker.logonsystem.eu/ACCC1.11-EN.pdf), so an `IN` from either port selects or writes too, with a byte that is [the emulator's choice](limits.en.md#conditions).

A `crtc` condition matches each write to a register by the number the chip's address register holds, 0 to 31, of which [R0 to R17 are the chip's](https://web.archive.org/web/20220626023757id_/https://cpctech.cpcwiki.de/docs/hd6845s/hd6845sp.htm). It gives the byte the chip was given, of which the register keeps as many bits as it has.

It matches where the chip takes the write. On types 3 and 4 that is [an `OUT (C),r`'s 4th µs rather than its 3rd](https://shaker.logonsystem.eu/ACCC1.11-EN.pdf); an `OUT (n),A` reaches every type in its 3rd µs and an `OUTI` in its 5th. A register selected is no write: `in` and `out` on `&BC00` with the mask `&4300` find it.

## Stopping

A run given conditions in `until` stops at the first match. An `execute` stops before the instruction, so the machine stands at it unrun; any other stops at the end of the instruction that made the access, between instructions as every run ends. A run never stops before its own first instruction, so one that begins where an `execute` stopped the last run runs that instruction first.

An instruction that repeats, `LDIR` and its kin, begins again at its own address each time, since [the program counter is decremented by two and the instruction is repeated](https://www.zilog.com/docs/z80/um0080.pdf). It is matched each time: an `LDIR` that copies five bytes is five matches.

## Gathering

Conditions in `gather` are listed rather than stopped at. Each match gives its tick, its address, port or register, and where the monitor's beam stood. An access also gives its byte and, where an instruction made it, `pc`, where that instruction begins. Where the address alone does not say which byte it was, a match also gives `location`, and `pc_location` for its instruction.

A list fills at 128 matches, or 32 where a condition captures. It also lists what the rest of that instruction matches, and what the response to an interrupt taken at its end matches, then stops the run. The next run gathers on from there, and nothing is lost between them.

Where `until` stops a run before an instruction, the run that begins there runs it, and gathers and counts its match. An access that stops a run is gathered and counted by the run it stops. So the matches a run gathers are those a run stopped at each in turn would stop at.

Given `gather_last`, a run keeps the last 128 matches instead, or 32, and runs on past them, so one that stops lists what led there.

## Values

`value`, with `value_to` for a range, matches an access only where its byte lies between them: the byte read or written, a port's byte written, or a register's byte given. One condition on the Gate Array's port picks out the writes that set its mode, its ROMs and its interrupt counter, `&80` to `&BF`, from those that choose its pens and inks, [each command named by the byte's top two bits](https://web.archive.org/web/20260710174425/https://www.grimware.org/doku.php/documentations/devices/gatearray).

`changes` matches a write only where it leaves the byte, or the register as it keeps it, holding other than it held. With `value`, it is the write that makes the byte that value: the moment a game's counter becomes 6, rather than every frame it is written 6 again.

A write beneath a CPC's enabled ROM is held to the RAM it lands in, and a write to a Spectrum's ROM changes nothing. A port read's byte is [never tested](limits.en.md#conditions).

## Memory as it matches

`when` names an address or a location and the bytes that must stand there, 1 to 8, written as `find` takes them, `??` for a byte that may be anything. A routine run while a game is in one state, or a BASIC line reached, is then one stop rather than many.

The bytes are read through the paging and a CPC's ROMs, or at a location whatever is paged in, at the moment of the match. For an instruction that is before it begins. For an access it is the tick the access is made, so a write's own byte has landed and the bytes its instruction writes after it have not. A stop or a capture on an access is made at the end of its instruction, so either may find other bytes.

A word is written a byte at a time. `LD (nn),HL` [loads L to the address and H to the one after](https://www.zilog.com/docs/z80/um0080.pdf), [the first before the second](https://worldofspectrum.org/faq/reference/48kreference.htm), so a word it writes is asked for on its high byte. A condition there matches every such write, even of the value already held, and never a write of the low byte alone. A `PUSH` [writes the high byte first](https://www.zilog.com/docs/z80/um0080.pdf), so it is asked for on its low byte. `changes` on the byte written last tests it alone, so it passes over a word that changed only in its other byte.

A `when` on both bytes matches the write that completes the value. It also matches the first of the two writes wherever that byte, beside the other as it still stands, reads as the value, so both writes of one word may match.

## Capturing

A condition in `until` or `gather` may capture the machine at each match, so that what would be read after a stop comes with the match, in its `captured`:

- `values`, the processor's, each by the path `inspect` reads it at, such as `cpu.a`.
- `memory`, spans read as `peek` reads them, from an address, a location, or where SP or PC points.

An instruction about to begin captures the machine as it finds it. An access captures it as the instruction leaves it at its end, every access of one instruction alike, so both writes of a `PUSH` capture the stack pointer it leaves. A match of several conditions captures what each of them names.

An interrupt taken at the end of the instruction is accepted before the capture and answered after it. The capture then has the instruction's program counter and stack, but IFF1 clear, as [the processor clears it as it takes the interrupt](https://www.zilog.com/docs/z80/um0080.pdf), and IFF2 too if the interrupt is INT. An access the response itself makes captures the machine at the response's end.

A request's captures name at most 16 values and spans together, and read at most 64 bytes.

## Counting

Conditions in `count` are counted rather than listed. Each place that matches is answered once, with how many times it matched, executes first, then reads, writes, ports and the registers of the PSG and the 6845. Each place is told by its first match: its tick, where its instruction began, and for an instruction the bytes it was fetched as, so code a program writes, runs and wipes still says what ran.

A place in memory is a location. On a CPC the lower ROM's `&0038` and the RAM's are two places, and so are two banks at one address. A byte the processor reaches at two addresses is one place, told by the address of its first match.

`count_by` chooses what a place is:

| `count_by` | A place is | Fills at |
| --- | --- | --- |
| `address` | The address, location, port or register | 256 places |
| `pc` | Where the instruction that made the access begins | 256 places |
| `range` | A run of places of one kind with no gap | Never |

By `pc`, a count of the writes to a screen says which instructions wrote it and how many writes each made. The response to an interrupt is no instruction, so what it does is then not counted. A port is counted by the whole address on the bus, so one whose address carries the value written, as `OUT (n),A` puts A on the high byte, counts at as many places as there are values.

A count that fills keeps the rest of the instruction that filled it and stops the run, as a gathering does; the next run counts afresh. A count is a gathering tallied by place.

## Ranges

A count by range says which stretches of memory a program runs, reads or writes. Places of one kind whose bytes follow one another, both at the addresses the processor reached them at and in the one memory that holds them, make one range. No range runs from the lower ROM's `&3FFF` into the RAM's `&4000`, nor across a 6128's blocks where the processor reads them apart.

An instruction covers the bytes it fetched, so code laid end to end is one range, an instruction run from inside another's operand belongs to that one's range, and an instruction jumped over ends it. One longer than four bytes, which only a chain of prefixes makes, is known by its first four. A byte read or written is one byte, and ports and registers follow one another by number.

Each range gives its first place and its last, the first's location where the address does not say it, how many places it holds and how many times they matched. The answer lists the first 256 ranges, and `ranges_counted` says how many there were.

## Into a file

An answer is bounded to what a model can take in. Given a `path`, a run or a call writes what `gather` and `count` find to a new file instead, a line of JSON for each match, place or range, as the answer would list it, its `list`, `gather` or `count`, first, and the matches before the places. The answer names the file by its path and its SHA-256, and says how many lines each list holds.

Written to a file, a count never fills, so a run by frames counts all its frames. A gathering fills at 1048576 matches, some 100MB, or some 750MB where each captures all a request may name.

The file is made before the run begins, and a request whose file cannot be made is refused with the machine as it stood. It stands empty through the run and is written once the run is over, before the answer. One that cannot be written whole is taken away again: the request, which is not taken back, is refused with how far it ran and where the machine stands, and journaled without the file.

## What a read is

A read is the program reading memory as data. The bytes of an instruction are never one: its opcodes are told by the processor's M1, the signal it asserts as it fetches one, and its operands by the emulator, which knows them where the bus does not. The return address an interrupt's response pushes is a write no instruction made, so its match names none.

What conditions cannot ask is on [the limits](limits.en.md#conditions).
