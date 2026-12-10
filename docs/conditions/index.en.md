---
title: Conditions
description: Telling a run where to stop and what to watch on the way, by instruction, memory, port and chip register, and listing or counting what it sees, in the answer or in a file.
order: 5
---

A run can be told where to stop, and what to watch for on the way. One condition can say either.

## Three lists

`run` and `call` take three lists of conditions. Each list holds at most 16.

| List | What it does with a match | Most in one answer |
| --- | --- | --- |
| `until` | Stops the run at the first match | Every match where it stopped, since one instruction can meet several conditions |
| `gather` | Lists each match, with what it found | 128 matches, or 32 where a condition captures |
| `count` | Counts the matches by the place they matched | 256 places, or the first 256 ranges |

## An example

TXT OUTPUT, the CPC firmware's routine at `&BB5A`, prints the character in register A. A condition on that address that captures A reads the text as it is printed.

Open a CPC 6128 and wait for BASIC. Type a line without its RETURN, because `type` takes no conditions:

```json
{"name": "machine_open", "arguments": {"machine": "cpc6128"}}
```

```json
{"name": "run", "arguments": {"handle": "cpc6128-1", "frames": 78}}
```

```json
{"name": "type", "arguments": {"handle": "cpc6128-1", "text": "PRINT \"HELLO\""}}
```

Then hold RETURN through a run that gathers every call to TXT OUTPUT:

```json
{"name": "run", "arguments": {"handle": "cpc6128-1", "frames": 6, "keys": ["RETURN"], "gather": [{"execute": "&BB5A", "capture": {"values": ["cpu.a"]}}]}}
```

```json
{
  "ticks": 479225,
  "stopped": "frames",
  "gathered": [
    {"tick": 12382169, "execute": "&BB5A", "captured": {"values": {"cpu.a": 13}}},
    {"tick": 12383549, "execute": "&BB5A", "captured": {"values": {"cpu.a": 10}}},
    {"tick": 12399301, "execute": "&BB5A", "captured": {"values": {"cpu.a": 72}}},
    {"tick": 12411381, "execute": "&BB5A", "captured": {"values": {"cpu.a": 69}}},
    "…"
  ]
}
```

![The run's 479225 ticks as a line, with a mark at each of the 16 matches: CR and LF, H, E, L, L, O, CR and LF, R, e, a, d, y, and CR and LF. until would stop at the first mark, and gather lists all 16](gathered.svg)

The 16 characters are `HELLO` and `Ready`, each after a new line, and a last new line. A new line on a CPC is two characters, a carriage return, 13, and a line feed, 10. The same condition in the other lists:

- **In `until`**, it stops the run at the first match, before TXT OUTPUT runs.
- **In `count`**, it gives one place, `&BB5A`, matched 16 times.

## Kinds of condition

| Condition | Matches | A stop leaves the machine |
| --- | --- | --- |
| `{"execute": address}` | An instruction about to begin there | Before it, not yet run |
| `{"read": address}` | A byte read there as data | At the end of the instruction |
| `{"write": address}` | A byte written there | At the end of the instruction |
| `{"in": port, "mask": bits}` | A port read | At the end of the instruction |
| `{"out": port, "mask": bits}` | A port written | At the end of the instruction |
| `{"psg": register}` | A write to a register of a CPC's or a +2's PSG | At the end of the instruction |
| `{"crtc": register}` | A write to a register of a CPC's 6845 | At the end of the instruction |

A condition can add:

| Option | What it adds | On |
| --- | --- | --- |
| `to` | The last address, location or register of a range | Every kind but `in` and `out` |
| `value`, and `value_to` for a range | The bytes it matches | Every kind but `execute` and `in` |
| `changes` | Only a write that changes what it writes to | `write`, `psg` and `crtc` |
| `when` | Bytes that memory must hold as it matches | Every kind |
| `capture` | What to read from the machine at each match | Every kind, in `until` and `gather` |

## Stopping

A run with conditions in `until` stops at the first match:

- **`execute`** stops before the instruction, so the machine is at that instruction, not yet run.
- **Every other kind** stops at the end of the instruction that made the access, between instructions, where every run ends.

A run never stops before its own first instruction. So a run that starts where an `execute` stopped the last one runs that instruction first.

## Gathering

Conditions in `gather` are listed rather than stopped at. Each match gives:

- `tick`, when it matched;
- its address, port or register;
- `beam_x` and `beam_y`, where the monitor's beam was, counted as [`monitor`](../pictures/index.en.md#the-monitor) counts them;
- for an access, its byte, and `pc`, where the instruction that made it begins;
- `location`, and `pc_location` for its instruction, where the address alone does not say which byte it was.

The list is full at 128 matches, or 32 where a condition captures. The run then lists what the rest of that instruction matches, and what the response to an interrupt taken at its end matches, and stops. The next run gathers on from there, and no match is lost between them.

Given `gather_last`, a run keeps the last 128 matches instead, or 32, and runs on past them. A run that stops then lists what led to its stop.

## Counting

Conditions in `count` are counted rather than listed: a count is a gathering tallied by place. The answer gives each place that matched, once, with how many times it matched. Executes come first, then reads, writes, ports, and the registers of the PSG and the 6845.

`count_by` chooses what a place is:

| `count_by` | A place is | Full at |
| --- | --- | --- |
| `address` | The address, location, port or register | 256 places |
| `pc` | Where the instruction that made the access begins | 256 places |
| `range` | A stretch of neighbouring places of one kind | Never |

Counted by `pc`, the writes to a screen say which instructions wrote it, and how many writes each made.

Each place is described by its first match: its tick, where its instruction began, and for an instruction the bytes it was fetched as. So code that a program writes, runs and wipes still shows what ran.

A place in memory is a location. On a CPC, the lower ROM's `&0038` and the RAM's `&0038` are two places, and so are two banks at one address. A byte the processor reaches at two addresses is one place, described by the address of its first match.

A count that is full finishes the instruction that filled it and stops the run, as a gathering does. The next run counts afresh.

## Ranges

A count by range shows which stretches of memory a program runs, reads or writes. [Tasks](../tasks/index.en.md#seeing-which-code-runs) draws one.

Places of one kind make one range where their bytes follow one another, both at the addresses the processor reached them at and in the memory that holds them. So no range runs from the lower ROM's `&3FFF` into the RAM's `&4000`, or across a 6128's blocks where the processor reads them apart.

An instruction covers the bytes it was fetched from:

- code laid end to end is one range;
- an instruction run from inside another's operand belongs to that one's range;
- an instruction jumped over ends the range.

A byte read or written covers that byte. Ports and registers follow one another by number.

Each range gives its first place and its last, the first's location where the address does not say it, how many places it holds, and how many times they matched. The answer lists the first 256 ranges, and `ranges_counted` says how many there were.

## Values and changes

`value`, with `value_to` for a range, matches an access only where its byte lies between them: the byte read or written, the byte written to a port, or the byte given to a register.

For example, one condition on the Gate Array's port can pick out the writes that set its mode, its ROMs and its interrupt counter, `&80` to `&BF`, from those that choose its pens and inks. [The byte's top 2 bits name each command](https://web.archive.org/web/20260710174425/https://www.grimware.org/doku.php/documentations/devices/gatearray).

`changes` matches a write only where it leaves the byte, or the register's kept bits, different from before. With `value`, it matches the write that makes the byte that value: the moment a game's counter becomes 6, not every frame it is written 6 again.

A write under a CPC's enabled ROM is tested against the RAM it lands in. A write to a Spectrum's ROM changes nothing. A port read's byte is [never tested](../limits.en.md#conditions).

## Memory as it matches

`when` names an address or a location, and 1 to 8 bytes that must be there. Write them as `find` takes them, with `??` for a byte that may be anything. With `when`, a condition on a routine that runs all the time can stop the run only where memory shows what you want. It can stop only once a game has reached its third level, for example, or BASIC a given line.

The bytes are read at the moment of the match, through the paging and a CPC's ROMs, or at a location whatever is paged in:

- **For an instruction**, before it begins.
- **For an access**, at the tick the access is made. A write's own byte has landed, but the bytes its instruction writes after it have not.

A stop or a capture on an access is made at the end of its instruction, so either may find other bytes than `when` tested.

## Capturing

A condition in `until` or `gather` can capture the machine at each match, so that what you would read after a stop comes with the match, in `captured`:

- `values`, the processor's registers, each by the path `inspect` reads it at, such as `cpu.a`;
- `memory`, spans read as `peek` reads them, from an address, a location, or where SP or PC points.

An instruction about to begin is captured as the machine is before it. An access is captured as its instruction leaves the machine, at its end, and every access of one instruction alike. So both writes of a `PUSH` capture the stack pointer it leaves.

A match of several conditions captures what each of them names. A request's captures name at most 16 values and spans together, and read at most 64 bytes.

## Addresses and locations

An instruction, a read or a write can be named by its location instead of its address, as [Memory](../memory/index.en.md) explains. The condition then matches that byte at whatever address the processor reaches it, and nothing else that address reaches.

On a CPC, `&0038` is the firmware's while the lower ROM is enabled and the RAM's while it is not, and `lower rom &0038` is only ever the firmware's. On a +2, `ram &1C123` matches a write to bank 7 while bank 7 is paged in at `&C000`, and no write to `&C123` while another bank is there. A range of locations keeps to one memory.

## Ports

A port is matched on the address lines its device decodes, which `mask` names. A CPC's chips each answer a few lines of the address, not one number. `{"out": "&FE", "mask": "&01"}` is a Spectrum's ULA port, whose bit 4 is [the speaker](https://worldofspectrum.org/faq/reference/48kreference.htm).

A port read gives the byte the processor took. On a CPC that byte can change over the ticks an `IN` holds the read, and the match gives the one the processor took at the end. On a Spectrum the ULA gives the byte on the tick the processor takes it.

## The PSG

A `psg` condition names a register by its number, 0 to 15, as SOFT 968 numbers them. A match gives the byte the chip was given. A register narrower than 8 bits keeps only its low bits.

A CPC's processor reaches its PSG through the PPI: [port A carries the data, and the top 2 bits of port C the function](https://github.com/tulinmola/colophon-emulator/blob/main/docs/cpc/sound.en.md#the-8255). A +2's processor reaches its PSG on its own bus: [`&FFFD` selects a register and `&BFFD` writes it](https://github.com/tulinmola/colophon-emulator/blob/e2c7278c3ecee3f59b8e43011a8a6e4b02b6fb7c/src/spectrum.h). A 48K has no PSG.

A register address above 15 [selects no register](https://github.com/tulinmola/colophon-emulator/blob/main/docs/cpc/sound.en.md#an-address-above-15), and the chip powers on with none selected. So a `psg` condition matches nothing until a byte from 0 to 15 selects a register.

## The 6845

A CPC's 6845 answers an I/O request with A14 low. [Its registers are selected through `&BCxx` and written through `&BDxx`](https://web.archive.org/web/20220626145908id_/https://cpctech.cpcwiki.de/docs/crtcnew.html).

A `crtc` condition matches each write to a register, by the number the chip's address register holds, 0 to 31. [R0 to R17 are the chip's registers](https://web.archive.org/web/20220626023757id_/https://cpctech.cpcwiki.de/docs/hd6845s/hd6845sp.htm). A match gives the byte the chip was given, of which the register keeps as many bits as it has.

Selecting a register is not a write. To find it, use `in` and `out` on `&BC00` with the mask `&4300`.

## Into a file

An answer is limited to what a model can take in. Given a `path`, a run or a call writes what `gather` and `count` find to a new file instead. The file has one line of JSON for each match, place or range, as the answer would list it, with its list, `gather` or `count`, first. The matches come before the places.

The answer names the file by its path and its SHA-256, and says how many lines each list holds.

In a file, a count is never full, so a run by frames counts all its frames. A gathering is full at 1048576 matches: some 100MB, or some 750MB where each match captures all a request may name.

The server creates the file before the run begins. If it cannot, the request is refused, with the machine as it was. The file stays empty through the run and is written after it, before the answer. If it cannot be written whole, the server deletes it. The request, which has run and is not undone, is then refused with how far it ran and where the machine is, and is journaled without the file.

## Details

**Repeating instructions.** An instruction that repeats, `LDIR` and its kin, begins again at its own address each time, since [the program counter is decremented by two and the instruction is repeated](https://www.zilog.com/docs/z80/um0080.pdf). It is matched each time: an `LDIR` that copies 5 bytes is five matches.

**Gathering and stopping agree.** Where `until` stops a run before an instruction, the next run runs it, and gathers and counts its match. An access that stops a run is gathered and counted by the run it stops. So a gathering lists exactly the matches that a series of runs, each stopping at the next match, would stop at.

**What a read is.** A read is the program reading memory as data. The bytes of an instruction, its operands among them, are never reads.

**An interrupt's own write.** The return address that an interrupt's response pushes is a write that no instruction made, so its match names no instruction.

**Interrupts and captures.** An interrupt taken at the end of an instruction is accepted before the capture and answered after it. The capture has the instruction's program counter and stack, but IFF1 clear, since [the processor clears it as it takes the interrupt](https://www.zilog.com/docs/z80/um0080.pdf), and IFF2 too if the interrupt is INT. An access that the response itself makes is captured at the response's end.

**Interrupts and counts by `pc`.** The response to an interrupt is not an instruction, so what it does is not counted by `pc`.

**Ports counted by address.** A port is counted by the whole address on the bus. So a port whose address carries the value written, as `OUT (n),A` puts A on the high byte, counts at as many places as there are values.

**Long instructions in ranges.** An instruction longer than 4 bytes, which only a chain of prefixes makes, is known by its first 4.

**Words and `when`.** A word is written a byte at a time:

- `LD (nn),HL` [loads L to the address and H to the one after](https://www.zilog.com/docs/z80/um0080.pdf), [the first before the second](https://worldofspectrum.org/faq/reference/48kreference.htm). So to catch the word it writes, ask for its high byte. The condition matches every such write, even of the value already held, and never a write of the low byte alone.
- A `PUSH` [writes the high byte first](https://www.zilog.com/docs/z80/um0080.pdf), so ask for its low byte.
- `changes` on the byte written last tests that byte alone, so it misses a word that changed only in its other byte.
- A `when` on both bytes matches the write that completes the value. It also matches the first of the two writes wherever that byte, beside the other as it still is, reads as the value. So both writes of one word may match.

**PSG writes on a CPC.** The emulator runs the PSG at each access to the PPI. So each access that leaves port C giving WRITE to a selected PSG is a write and a match. An `IN` from the PPI, and setting or resetting one of the PPI's bits, are among them, often writing the same byte to the same register again.

**6845 writes from `IN`.** The 6845 takes its direction from the port's address, [not from the processor's RD and WR](https://shaker.logonsystem.eu/ACCC1.11-EN.pdf). So an `IN` from either port selects or writes too, with a byte that is [the emulator's choice](../limits.en.md#conditions).

**When the 6845 takes a write.** A `crtc` condition matches where the chip takes the write. The Compendium counts an instruction's time in microseconds, of 4 ticks each. On types 3 and 4 the chip takes [an `OUT (C),r` in its 4th microsecond rather than its 3rd](https://shaker.logonsystem.eu/ACCC1.11-EN.pdf). An `OUT (n),A` reaches every type in its 3rd microsecond, and an `OUTI` in its 5th.

What conditions cannot do is on [the limits](../limits.en.md#conditions).
