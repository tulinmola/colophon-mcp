---
title: Machines
description: Opening a machine by name, from a snapshot or from a state file, reading and writing its registers, and giving it discs, tapes and snapshots.
order: 3
---

Each machine here is the emulator's, under the name its command line gives it: the same RAM, the same firmware in the same sockets, and a disc interface where the real machine had one.

## Opening a machine

`machine_open` takes one of the five names on [the emulator's list](https://github.com/tulinmola/colophon-emulator/blob/main/docs/machine.en.md#the-five-names): `cpc6128`, `cpc664`, `cpc464`, `spectrum48` or `spectrumplus2`. There is no default.

```json
{"name": "machine_open", "arguments": {"machine": "cpc6128"}}
```

```json
{
  "handle": "cpc6128-1",
  "machine": "cpc6128",
  "tick": 0,
  "crtc_type": 0,
  "memories": [
    {"name": "ram", "last": "&1FFFF"},
    {"name": "lower rom", "last": "&3FFF"},
    {"name": "upper rom 0", "last": "&3FFF"},
    {"name": "upper rom 7", "last": "&3FFF"}
  ],
  "drives": [{"name": "A", "heads": 1}]
}
```

The answer gives:

- `handle`, the name every later request uses for this machine;
- `files`, left out above: each file read to open the machine, with its path and SHA-256;
- `tick`, the machine's clock count, 0 at power-on;
- `memories`, which [Memory](memory/index.en.md) explains;
- `drives`, the disc drives, which [Drives](#drives) explains.

The server reads the firmware from the directory it was started with, as [Installing](install.en.md#the-firmware) explains.

`machine_list` lists the open machines and the states kept from each. `machine_close` closes a machine and drops its states, once the requests sent to it before are done.

### From a snapshot or a state file

Given `snapshot`, `machine_open` fits the machine's firmware and then loads the snapshot, as the command line does. [Snapshots](#snapshots) lists the formats.

Given `state`, a file that `state_save` wrote, it opens the machine as the state was kept. [States and findings](findings/index.en.md#state-files) explains state files.

### A CPC's 6845

A CPC's 6845, the chip that times its picture, comes in five types, 0 to 4, numbered as [the Compendium](https://shaker.logonsystem.eu/ACCC1.11-EN.pdf) numbers them. Give `crtc_type` to choose one. Without it, a CPC gets type 0, the type of the first CPCs. [The emulator's pages](https://github.com/tulinmola/colophon-emulator/blob/main/docs/cpc/crtc-types.en.md#the-13-differences) list how the types differ.

## Registers and chips

`inspect` reads anything the machine holds, by its path in the emulator's own struct for the machine, `cpc_t` or `spectrum_t`. A path is written as C writes a field: `cpu.pc`, `crtc.registers[12]`, `fdc.units[0].head`. A path that ends at a struct or an array reads all of it:

```json
{"name": "run", "arguments": {"handle": "cpc6128-1", "frames": 78}}
```

```json
{"name": "inspect", "arguments": {"handle": "cpc6128-1", "path": "crtc.registers"}}
```

```json
{
  "path": "crtc.registers",
  "value": [63, 40, 46, 142, 38, 0, 25, 30, 0, 7, 0, 0, 48, 0, 0, 0, 0, 0]
}
```

These are the 6845's registers R0 to R17 at BASIC's prompt: R1 is 40 characters a line and R6 is 25 rows, the firmware's screen.

Fields keep the names the emulator's headers give them, and an enumeration gives its value's name. `inspect` does not follow pointers: read memory with `peek`.

The fields a program works with most, the chips' registers and counters, are listed in the tool's description. Most other fields are the chips' inner workings, the board's wiring and the drives, or the emulator's machinery for stepping the chips a tick at a time, which no real chip holds as such.

### Writing them

`set` writes by the same paths. It writes every value it is given or none. After a write, a CPC's memory map is worked out again from its new registers, and a Spectrum's ULA moves to the tick of the frame that its `frame_tick` names.

`set` refuses a value the emulator could not run from, and the refusal says what would do. The machine is left as it was. It refuses:

- a change to what the machine was opened as: the RAM's size, the monitor's size, a CPC's 6845 type, a Spectrum's model and its ULA's frame;
- an index past what the emulator uses, such as the pen that picks an ink, the PSG's selected register or the disc controller's chosen drive;
- a RAM configuration other than 0 on a 464 or a 664, or a bank register on a 48K, which have no more memory to page;
- WAIT on a Spectrum's bus, which nothing there drives, and which would stop its processor for good.

## Discs

A disc or a tape is given as a file. The server reads it whole and copies it into the machine, and the answer names it by its SHA-256 with the tick it went in at. Nothing the machine does changes the file.

`disc_insert` puts a DSK image, of the original or the extended layout, in a CPC's drive A, or B if the machine has a drive there. It leaves room for every track the disc can hold to be formatted again, as the command line does with `--disc`.

A disc can go in write-protected. The drive then tells the disc controller so, as a real drive does, and the controller writes and formats nothing on it.

What the machine writes goes to its own copy of the disc. That copy is lost when another disc takes its place, unless a state kept while it was in the drive is restored.

### When a disc is ready

A drive whose motor is turning reports a disc ready [at the third index pulse after it goes in, 600 ms](https://github.com/tulinmola/colophon-emulator/blob/main/docs/cpc/discs.en.md#ready). AMSDOS leaves the motor turning for [5 seconds after it reads](https://web.archive.org/web/20260721051000/https://cpctech.cpcwiki.de/docs/amsdos.asm). So a disc put in during those 5 seconds, and read within 600 ms of going in, is reported missing. After `disc_insert`, run the machine 31 frames, a little over 600 ms, before it reads the disc.

### Saving a disc

`disc_save` writes the disc in a drive to a new file, as the command line does with `--save-disc`. The image has the extended layout, names the emulator as its creator and records where each sector lies. So even a disc the machine never wrote to may come out with another hash than the file it came from. `modified` in the answer says whether the machine wrote to the disc since it went in.

The image holds the disc as it is now. If the program is still saving, the image holds as much as it has written.

### Drives

| Machine | Drives as opened |
| --- | --- |
| `cpc6128`, `cpc664` | One head on connector A, nothing on B |
| `cpc464` | None: it has no disc interface |
| `spectrum48`, `spectrumplus2` | None |

`machine_open`'s `drives` puts a drive of one or two heads on either connector of a 664 or a 6128, replacing what is there, as the command line's `--drive-b` does on B. A 464 refuses it.

A drive of one head reads only the first side of a double-sided image, as a 3" drive reads the side of a disc that faces its head. Such an image needs a drive of two heads. A disc goes only into a drive the machine has.

### How a disc image is read

Two cases follow [how the emulator lays a disc out](https://github.com/tulinmola/colophon-emulator/blob/main/src/floppy.h):

- **A sector stored as several readings** in an extended image gives one reading each revolution, in turn.
- **A sector stored shorter than its size code** reads on into whatever follows it on the track.

## Tapes

`tape_insert` puts a tape in a machine's deck:

| File | Machines |
| --- | --- |
| `.tzx` | Any |
| `.cdt` | A CPC |
| `.tap` | A Spectrum. Its bare blocks carry only the Spectrum ROM's timings. |

[The emulator plays 5.7 seconds of leader tape first](https://github.com/tulinmola/colophon-emulator/blob/main/docs/cpc/cassette.en.md#the-leader-tape), less any silence the image has before its first edge.

**On a Spectrum**, the deck presses PLAY as the tape goes in, because the machine has no motor control. The tape plays from that tick on, whatever the machine does. After the leader tape, a header's pilot tone lasts 5 seconds. So put a tape in just before the program asks for it, as `LOAD ""` does.

**On a CPC**, the tape moves only while the machine runs the cassette motor, on bit 4 of its PPI's port C. [The reel follows the motor 50 ms late](https://github.com/tulinmola/colophon-emulator/blob/main/docs/cpc/cassette.en.md#the-reel). The firmware runs the motor only to read or write, so a tape can go in at any time before `RUN"` asks for it. A 664 or a 6128 reads from its disc drive until you type `|TAPE`, which turns the firmware back to the cassette.

### Timings and stops

A tape's timings are counted in a 48K's clock cycles, its T-states, and [the emulator turns them into the machine's own ticks](https://github.com/tulinmola/colophon-emulator/blob/e2c7278c3ecee3f59b8e43011a8a6e4b02b6fb7c/src/tzx.h). A header's pilot pulse of 2168 T-states is 2197 of a +2's ticks.

[The TZX format](https://worldofspectrum.net/TZXformat.html) has a block that [stops the tape](https://github.com/tulinmola/colophon-emulator/blob/main/docs/spectrum/tape.en.md#stops-and-the-final-edge) "ONLY if the machine is an 48K Spectrum". It stops a 48K's tape. It stops a +2's once the program has locked the +2's bank register, as 48 BASIC does. A CPC passes over it, as [the format's notes for the Amstrad](https://web.archive.org/web/20260721052615/https://cpctech.cpcwiki.de/docs/cdtcpc.html) ask.

## Snapshots

`snapshot_save` writes a machine to a new snapshot file, as the command line does with `--save`. `machine_open` reads one as the command line does:

| Machine | Written | Read |
| --- | --- | --- |
| A CPC | An SNA of version 1 | An SNA, by the fields of version 1 |
| `spectrum48` | The 48K `.sna` | `.sna`, `.z80`, `.szx` |
| `spectrumplus2` | The 128K `.sna` | `.sna`, `.z80`, `.szx` |

A Spectrum's snapshot format is told by the file name's extension. So `snapshot_save` refuses a name ending `.z80` or `.szx`, which would be read back as another format. The answer names the file by its SHA-256, with the machine's tick.

A snapshot holds the machine's whole RAM, so your own tools can read it as an image of the RAM:

- **A CPC's**: all of it after a header of 256 bytes, in the order of the RAM's own locations.
- **A 48K's**: after a header of 27 bytes, from `&4000`. The 2 bytes below the stack pointer hold the program counter instead.
- **A +2's**: as [the 128K format lays it out](https://worldofspectrum.org/faq/reference/formats.htm). Banks 5, 2 and the one paged in come after the header. Then come the program counter, the bank register and a byte for TR-DOS, 0, then the "remaining RAM banks in ascending order". Where bank 5 or 2 is the one paged in, "the bank is actually included twice".

What a CPC snapshot of each version holds, and which versions are refused, is on [the emulator's page](https://github.com/tulinmola/colophon-emulator/blob/main/docs/cpc/snapshots.en.md). What a snapshot loses, which a state file keeps, is on [the limits](limits.en.md#machines).

## File sizes

The server refuses a file past its size limit without reading it:

| File | Limit |
| --- | --- |
| A snapshot | 8MB |
| A disc or a tape | 16MB |
| A state file | 128MB, and 32MB for its first line |

A state file whose first line is too long is refused after it is read.
