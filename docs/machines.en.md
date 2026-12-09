---
title: Machines
description: Standing a machine up by name, from a snapshot or from a state file, reading and writing what it holds, and giving it discs and tapes.
order: 3
---

A machine is stood up by the name the emulator's command line gives it, and wired as the command line wires it: the same RAM, the same firmware in the same sockets, and the disc interface where the machine has one.

## Opening a machine

`machine_open` takes one of the five names on [the emulator's list](https://github.com/tulinmola/colophon-emulator/blob/main/docs/machine.en.md#the-five-names): `cpc6128`, `cpc664`, `cpc464`, `spectrum48` or `spectrumplus2`. No machine is the default.

```json
{"name": "machine_open", "arguments": {"machine": "cpc6128"}}
```

```json
{"handle": "cpc6128-1", "machine": "cpc6128", "files": [{"sha256": "31c3668c67bea027dab698ece233c9434d9324f9ba7dac84db58f400b6689562"}, {"sha256": "ea65e0fb44ee93ede4b6c507509b7e5ddf497fb7155023bea91ef229469fa04d"}], "tick": 0, "crtc_type": 0, "memories": [{"name": "ram", "last": "&1FFFF"}, {"name": "lower rom", "last": "&3FFF"}, {"name": "upper rom 0", "last": "&3FFF"}, {"name": "upper rom 7", "last": "&3FFF"}], "drives": [{"name": "A", "heads": 1}]}
```

The answer gives the machine's handle, which every other request names it by, the files read to build it with their paths and SHA-256, its tick, its memories and its drives. The firmware is read from the directory the server was started with, as [installing it](install.en.md#the-firmware) says.

`machine_list` names the machines standing and the states kept of each, and `machine_close` puts one away, with its states, once what it was asked before is done.

A file the server reads is refused unread past its bound: a snapshot past 8MB, a disc or a tape past 16MB, and a state file past 128MB. A state file whose first line passes 32MB is refused once read.

Given `snapshot`, the machine loads it as the command line does, once its firmware is fitted. Given `state`, a file `state_save` wrote, it stands up as the state was kept, as [States and findings](findings.en.md#state-files) says.

## A CPC's 6845

A CPC's 6845 is of the type it is given, 0 to 4, numbered as [the Compendium](https://shaker.logonsystem.eu/ACCC1.11-EN.pdf) numbers them, and of type 0, the first CPCs' type, where it is given none. What sets the types apart is on [the emulator's pages](https://github.com/tulinmola/colophon-emulator/blob/main/docs/cpc/crtc-types.en.md#the-13-differences).

## Drives

| Machine | Drives as opened |
| --- | --- |
| `cpc6128`, `cpc664` | One head on connector A, nothing on B |
| `cpc464` | None: it has no disc interface |
| `spectrum48`, `spectrumplus2` | None |

`machine_open`'s `drives` puts a drive of one head or two on either connector of a 664 or a 6128, in place of what is there, as the command line's `--drive-b` does on B. A 464 refuses it.

A drive of one head reads the first side of a double-sided image, as a 3" drive reads the side of a disc that faces its head, so such an image wants a drive of two heads. A disc goes only into a drive the machine has.

## What a machine holds

`inspect` reads the emulator's own struct for the machine, `cpc_t` or `spectrum_t`, by the path a C expression gives a field of it: `cpu.pc`, `crtc.registers[12]`, `fdc.units[0].head`. Fields keep their headers' names, and an enum gives its enumerator's name. Pointers are not followed, and `peek` reads memory instead. A field that holds an address as a number, as `drives_wired_in` does, is left out with the pointers.

The fields a program works with most, the chips' registers and counters, are named in the tool's description. Most others are the chips' inner workings, the board's links and drives, or the emulator's machinery for stepping the chips a tick at a time, which no silicon holds as such.

`set` writes by the same paths, every value given or none. It refuses what the emulator could not run from, with the range that would do, and the machine stands as it was:

- A value past what the core indexes and sizes by without checking: the size of the RAM, a 64K machine's RAM configuration, the pen that picks one of the Gate Array's seventeen inks, the PSG's selected register, the disc controller's byte counts and chosen drive, the monitor's size, and the processor's count of cycles under way.
- A WAIT written on a Spectrum's bus, which nothing there drives and which would hold its processor for good.
- Another type for a CPC's 6845, in `crtc.type` or in a `crtc_line_end_rooms` entry's copy of it.
- Another model for a Spectrum, or another frame for its ULA, fixed for the life of the chip.
- A bank register on a 48K, or `latching_bank_register` set there, which would page past its 16K of ROM.

A CPC's memory map is worked out again after every write, and a Spectrum's ULA stands at the tick of the frame its `frame_tick` names.

## Discs

A disc or a tape is given as a file, read whole and copied into the machine, and named in the answer by its SHA-256 with the tick it went in at. Nothing the machine does reaches the file.

`disc_insert` puts a DSK image, of the original layout or the extended one, in a CPC's drive A, or B where the machine has a drive there. It leaves room past the image for every track the medium can hold to be formatted once more, as the command line does with `--disc`. A sector the extended layout stores as several readings gives one reading a revolution, in turn, and one stored shorter than its size code reads on into what follows it on the track, [as the emulator lays a disc out](https://github.com/tulinmola/colophon-emulator/blob/main/src/floppy.h).

A disc may go in write-protected, which the drive tells the disc controller as a real drive does; the controller then writes and formats nothing on it. What the machine writes lands in its copy, and is gone once another disc takes the copy's place, save what a state kept while it stood in the drive brings back.

A drive whose motor turns reports a disc ready [at the third index pulse after it goes in, 600 ms](https://github.com/tulinmola/colophon-emulator/blob/main/docs/cpc/discs.en.md#ready). AMSDOS leaves the motor turning for [5 seconds after it reads](https://web.archive.org/web/20260721051000/https://cpctech.cpcwiki.de/docs/amsdos.asm), so a disc put in meanwhile and asked for within 600 ms of going in is reported missing.

`disc_save` writes the disc in a drive to a new file, as the command line does with `--save-disc`. The image is of the extended layout, naming the emulator its creator and recording where each sector lies, so a disc nothing wrote to may come out with another hash than the file it went in from. `modified` says whether the machine wrote to it since it went in. The image holds the disc as it stands, and a save the program has not finished is on it as far as it has come.

## Tapes

`tape_insert` puts a tape in a machine's deck: a `.tzx` on any machine, a `.cdt` on a CPC and a `.tap` on a Spectrum, whose bare blocks carry only the Spectrum ROM's timings. [The emulator plays 5.7 seconds of leader tape first](https://github.com/tulinmola/colophon-emulator/blob/main/docs/cpc/cassette.en.md#the-leader-tape), less whatever silence the image keeps before its first edge.

**On a Spectrum** the deck presses PLAY as the tape goes in, since the machine has no motor line, and the tape plays from that tick on, whatever the machine does. After the leader tape, a header's pilot tone lasts 5 seconds, so a tape goes in just before the program asks for it, as `LOAD ""` does.

A tape's timings are a 48K's T-states, and [the emulator turns them into the machine's own](https://github.com/tulinmola/colophon-emulator/blob/e2c7278c3ecee3f59b8e43011a8a6e4b02b6fb7c/src/tzx.h), so a header's pilot pulse of 2168 T-states is 2197 of a +2's ticks. A block that [stops the tape](https://github.com/tulinmola/colophon-emulator/blob/main/docs/spectrum/tape.en.md#stops-and-the-final-edge) "ONLY if the machine is an 48K Spectrum", in [the TZX format](https://worldofspectrum.net/TZXformat.html)'s words, stops a 48K's, and a +2's once the program has locked its bank register, as 48 BASIC does.

**On a CPC** the tape moves only while the machine runs the cassette motor, on bit 4 of its PPI's port C, and [its reel follows the line 50 ms late](https://github.com/tulinmola/colophon-emulator/blob/main/docs/cpc/cassette.en.md#the-reel). The firmware runs the motor only to read or write, so a tape may go in at any time before `RUN"` asks for it. A cpc664 and a cpc6128 read tapes once `|TAPE` has turned the firmware's cassette routines back to the cassette.

A block that stops a Spectrum's tape is passed over on a CPC, as [the format's notes for the Amstrad](https://web.archive.org/web/20260721052615/https://cpctech.cpcwiki.de/docs/cdtcpc.html) ask.

## Snapshots

`snapshot_save` writes a machine to a new file, as the command line writes one with `--save`, and `machine_open` reads one as the command line does:

| Machine | Written | Read |
| --- | --- | --- |
| A CPC | An SNA of version 1 | An SNA, by the fields of version 1 |
| `spectrum48` | The 48K `.sna` | `.sna`, `.z80`, `.szx` |
| `spectrumplus2` | The 128K `.sna` | `.sna`, `.z80`, `.szx` |

A Spectrum's snapshot is told apart by the file name's extension, and none is written to a name ending `.z80` or `.szx`, which would be read back as another format. The answer names the file by its SHA-256 with the machine's tick.

A snapshot keeps the machine's RAM whole, so the file is an image of it for a client's own tools:

- **A CPC's**: all of it after a header of 256 bytes, by the RAM's own locations.
- **A 48K's**: after a header of 27 bytes, from `&4000`, save the two bytes below the stack pointer, which carry the program counter.
- **A +2's**: as [the 128K format lays it out](https://worldofspectrum.org/faq/reference/formats.htm): banks 5, 2 and the one paged in after the header, then the program counter, the bank register and a byte for TR-DOS, 0, then the "remaining RAM banks in ascending order", and where bank 5 or 2 is the one paged in, "the bank is actually included twice".

What a CPC's snapshot of each version carries, and which it refuses, is on [the emulator's page](https://github.com/tulinmola/colophon-emulator/blob/main/docs/cpc/snapshots.en.md). What a snapshot loses, which a state file keeps, is on [the limits](limits.en.md#machines).
