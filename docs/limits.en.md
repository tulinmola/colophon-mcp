---
title: Limits
description: What the server does not do, or does in part, and what that costs an agent, one entry to a limit.
order: 9
---

Every limit of the server stands here, one entry to a limit, and a limit lifted takes its entry with it. An entry ends with what it rests on: *missing* where the server lacks what would lift it, *ours* where it is a choice the server made and another would do. A limit of the emulator's is linked to [the emulator's own limits](https://github.com/tulinmola/colophon-emulator/blob/main/docs/limits/index.en.md) rather than told again.

## Running

**Keys are held for the whole of a run.** Nothing presses or lets go of a key partway through, so a stretch that wants a key for part of it is two runs. `step` and `call` take no keys. `set` can write the keyboard's lines, which then stay as written, through a call as through a run. *Basis:* missing.

**Typing keeps the command line's pace.** A program that reads the keyboard only now and then, or throws keys away while it is busy, loses those pressed between. It is typed at a character at a time, with runs between that stop where it reads the keyboard. *Basis:* ours.

**Typing takes no conditions.** What a character does is watched by typing the text before it, then holding the keys that type it through a run given the conditions, for as long as `type` holds a key, since the firmware repeats a key held longer. *Basis:* missing.

**A +2's own keys have no names.** Its cursor keys, DELETE, EDIT and the rest are each held as the two keys of the 48K's matrix they close, `CAPS` with `6` for the cursor down. Its two joysticks are [wired](https://github.com/tulinmola/colophon-emulator/blob/e2c7278c3ecee3f59b8e43011a8a6e4b02b6fb7c/src/spectrum.h) to the half-rows of 0 to 6 and 1 to 5, so a program reading them reads number keys, which `run` holds in their place. *Basis:* missing.

**A request cannot be taken back.** A client that stops waiting for a run leaves the machine to run the whole of what it asked, which the machine's tick in its next answer shows. [The bound on a request](running.en.md#where-a-run-ends) keeps that short. *Basis:* missing.

**A program that ends on a HALT with interrupts disabled ends its first run there.** The run stops short of the frames asked, so a picture of where the program ended takes a second run. *Basis:* ours.

**`call` waits for its own return and nothing else.** A routine that leaves another way, by jumping out or unwinding the stack beneath it, is left running. So is one that has not returned when the call stops, at its frames, at a condition of `until`, or with its gathering or its count full. A later run carries it on, and stops at its return only if `until` asks for the address the call was made from. *Basis:* ours.

**A called routine that halts with interrupts disabled waits for good.** `set` or a state restored takes the processor past the `HALT`, and another call wakes it for that call's routine alone. A processor woken from `HALT` for a routine that has not returned within its call is not halted again. *Basis:* ours.

**`call` leaves R, WZ and Q as they stood.** It pushes and jumps from outside the processor, in no time at all, where a `CALL` would have moved them. Only a routine that reads them can tell. *Basis:* ours.

## Conditions

**A condition lasts one request.** Nothing is kept on a machine between requests, so a stop wanted again is asked for again. *Basis:* missing.

**A count lasts one request.** Nothing joins the places or the ranges two requests count, so a stretch played with keys that change from one request to the next is put together by the client from each answer. *Basis:* missing.

**A byte is tested against one range.** A byte other than one value takes two conditions, or one where that value is 0 or `&FF`. A single bit takes more ranges the lower it is, and bits 2 to 0 more than a list holds. *Basis:* missing.

**`when` tests each byte against one value or none.** A 16-bit value in memory is tested whole, but not a range of values, a value other than one, a single bit, or bytes that do not lie within eight in a row. A condition takes one `when`, so of a state kept in two places too far apart, one is tested and the other read after the stop or captured. *Basis:* missing.

**No condition asks for a register, the beam or the paging.** A condition cannot ask what a processor's register holds, where the beam stands, or which bank or ROM is paged in, save by the location of the byte it matches. Those are read from what a gathering lists and captures, or by stopping and reading. *Basis:* missing.

**A capture reads the processor and memory alone.** The processor's values are read one at a time as the emulator holds them, so HL is `cpu.h` and `cpu.l`. A span starts at an address, a location, SP or PC, so the bytes where HL or IX points are read by stopping and reading. The 6845's and the Gate Array's registers are not captured, and a count captures nothing. *Basis:* missing.

**An access is captured at its instruction's end, not at the access.** What the instruction moves after the access is captured as moved, so the registers as the access found them are not seen: inside an instruction they stand in the emulator's own order of working, which no documentation grades. *Basis:* ours.

**Nothing here reads a run's file back.** A client reads it with tools of its own. An agent given this server's tools and no others has only the answer's lists, and reaches ranges past the first 256 only by narrowing the count's conditions and running again from a state kept before. *Basis:* missing.

**A count says how often, not when.** It tells a place's first match and nothing of when it matched again, in what order or for how long. The time a routine takes is read from the ticks of a run that stops at its start and its end. *Basis:* missing.

**A counted instruction keeps the bytes it first ran with.** One rewritten and run again at the same address is the same place, so what it held the second time is read by stopping there. *Basis:* ours.

**`gather_last` does not say how many it let go.** A count of the same conditions in the same run says how many there were, unless it fills and stops the run. *Basis:* missing.

**A port read's byte is never tested.** A CPC holds a read over several ticks and the processor takes the byte the last of them leaves, where a condition is decided on the first, so an `in` condition matches the port and not what it gives, on every machine. *Basis:* ours.

**A variable kept inside an instruction is never read.** Its bytes are the instruction's operand, so a read of it is never matched. The instruction holding it is found by `execute`, and what changes it by `write`. *Basis:* ours.

**A CPC's PSG writes are the emulator's count.** On the board the PSG is [wired to the PPI's ports A and C](https://web.archive.org/web/20220626135348/https://cpctech.cpcwiki.de/docs/psg.html), not to the processor's bus, so it sees no access to the PPI, and that [each access that leaves it writing is a write](conditions.en.md#the-psg) is the emulator's choice. A program that leaves WRITE standing while it reads the PPI's other ports is matched writing the same byte at every read. *Basis:* ours.

**Only writes to the PSG and the 6845 are conditions.** A register selected or read is found by watching the chip's ports with `in` and `out`: a CPC's PSG through the PPI, a +2's at `&FFFD`, a 6845's selection on `&BCxx`, as [Conditions](conditions.en.md#the-6845) shows, and its reads on `&BFxx`. *Basis:* missing.

**`changes` sees what a register holds, not what a write does.** A write that leaves a register as it was is no change, whatever the chip does on being written. Register 13 of the PSG restarts its envelope at every write, as [MAME](https://github.com/mamedev/mame/blob/b2a182f0b761030db051210494ed7c6b7e412eb6/src/devices/sound/ay8910.cpp) and [floooh's chips](https://github.com/floooh/chips/blob/9e88298ce56319953ac7a43213a1120359f7a3a6/chips/ay38910.h) both have it, so `changes` leaves out a restart that writes the same shape again. *Basis:* ours.

**What an `IN` gives the 6845 is the emulator's choice.** It is the top half of the port's address, where [the Compendium](https://shaker.logonsystem.eu/ACCC1.11-EN.pdf) does not settle it: it says an `IN A,(n)` gives A at a port no other device answers, and that with an `IN A,(C)` "the data on the data bus is sent". A `crtc` match gives what the emulator sent. *Basis:* ours.

**Conditions see nothing promised where `set` wrote the machinery.** `set` can write the processor into states the emulator never reaches of itself, such as an INT accepted at an opcode fetch. A run from one does what the core does with it, but the instruction run there is seen to begin by no condition, its accesses name no instruction, and they may capture nothing. *Basis:* ours.

## Memory

**No tool writes a ROM.** A ROM is what its file holds, which `machine_open` names by its hash. *Basis:* ours.

**An address alone names a byte only for now.** [A listing, a search by address, a span captured from an address and a program counter](memory.en.md#where-an-answer-gives-a-location) give the address alone, though the paging may put another byte there at another moment. The bytes are named for good by asking for them by location, or by `peek` at the address, which gives the location as it stands. *Basis:* ours.

**`find` keeps to one memory.** By location, a match may run on from one bank of a RAM into the next, which the processor may not reach one after the other, but never from one memory into another. No match wraps from the last address searched to the first. *Basis:* ours.

**`find` matches bytes, not instructions.** A relative jump holds no address and is found by no search for one, and an address a program works out as it runs is found by none. LOW JUMP [takes the top two bits of its address for the ROMs it enables](https://github.com/Bread80/CPC6128-Firmware-Source), so a search for an address in the lower ROM misses a LOW JUMP to it with either bit set. *Basis:* ours.

**Text is matched on seven bits.** No text asks for a byte whose bit 7 is clear, as `bytes` can, and a letter matches only in its own case. *Basis:* ours.

**`compare` sets two moments side by side, and nothing between them.** A byte written and written back meanwhile is not listed, and which instruction wrote a byte, and when, is found by a `write` condition. It says what each side holds, so a byte that went up, or down, or by so much is told by the client. *Basis:* ours.

**`compare` reads one memory of one name.** What the processor and the chips hold is read with `inspect`. Two states of one machine are compared by restoring one, and a state file by standing it up first. Another machine is compared only where its locations name what this one's do, a CPC with a CPC and a Spectrum with its own model, since a 48K's `ram &0000` is the processor's `&4000` and a +2's is bank 0. *Basis:* ours.

**`disassemble` does not tell code from data.** Bytes after a jump or a restart that never returns there are read as instructions, and so are the bytes a restart takes after it. Those are the error code after a Spectrum's `RST &08`, the calculator's literals after its `RST &28`, and the address after a +2's editor ROM's `RST &28`, which ["calls a routine in ROM 1"](http://www.fruitcake.plus.com/Sinclair/Spectrum128/ROMDisassembly/Files/Disassemblies/Spectrum128_ROM0.zip), as Paul Farrow's disassembly has it, and whatever a program's own restart takes. Only the word after a CPC's firmware restarts is known. *Basis:* missing.

**A CPC's firmware restart is told by its first three bytes.** They are the jump into the high kernel, so a program that keeps the jump but lays its own bytes where it lands, as Aliens does at `&B98A`, has each `RST &08` listed with a word after it all the same. A listing begun at the word reads it as instructions. *Basis:* ours.

**A listing by location judges a firmware restart by the first 64K's `&0008` and its like.** Under a 6128's RAM configuration 2 with the lower ROM disabled, the processor reads the second 64K there, so a restart may be listed one way by address and another by location. *Basis:* ours.

**A restart's word is given as it stands.** The reader works out what it says. A LOW JUMP's address is its low fourteen bits, and its top two the ROM state. A SIDE CALL's address is its low fourteen bits added to `&C000`, and its top two choose one of four ROMs. A FAR CALL's routine is at the far address its word points at, and a FIRM JUMP's address is the word itself. *Basis:* missing.

**A listing by location does not follow the paging.** It reads its memory as it lies, but an address an instruction holds is the processor's, so a listing of a +2's bank 7 writes a relative jump's target as `&1Cxxx`, its offset in the RAM, and a call's as `&Cxxx`. A relative jump out of the memory is written `$` and its distance, `JR $-&10`. *Basis:* ours.

**The only names are a CPC's firmware's, for three jumpblocks.** The low kernel jumpblock below `&0040` goes unnamed, because programs that take the machine over commonly use its restarts for their own. So do the maths entries past the main jumpblock and the line editor's, which SOFT 968 does not name, AMSDOS's own routines, and every routine of a Spectrum's ROM. A name says which entry an address is, not what runs there. *Basis:* missing.

**Only an address the instruction gives is named.** An entry reached through a register, as `JP (HL)` reaches one, through a table of addresses, or through FAR CALL's far address goes unnamed. *Basis:* missing.

## Pictures

**`monitor` shows the command line's window.** Nothing of the raster outside it is seen: the sync, the blanking and whatever a program draws past the window's edge. [The emulator's monitor has no flywheel](https://github.com/tulinmola/colophon-emulator/blob/main/docs/limits/index.en.md#the-parts-every-machine-shares), and a line a short frame never reaches keeps what an earlier pass left there. *Basis:* missing.

**`screen` draws memory in one mode and one palette.** A picture made by changing the mode, the inks or the screen's start partway down a frame, or by writing memory as the beam passes, is shown by `monitor` and not by `screen`. `screen` reads the 6845 as it stands when asked, which a program that splits its frame changes within it. *Basis:* missing.

**A base cannot carry R12's bits 3 and 2.** They say a row runs on past its 2K into the next 16K, as on a screen of 32K. A screen asked for no base reads them from the 6845, and one given a base reads as though they were clear. *Basis:* missing.

**Only a CPC's memory is drawn.** A Spectrum's picture is shown by `monitor`, and its memory is not drawn otherwise. *Basis:* missing.

**A picture is one picture.** Nothing lays several side by side or labels them, marks the beam's progress across memory, or marks what was written lately. An agent asks for each picture and compares them itself, and no tool waits for the picture to change. *Basis:* missing.

**No sound is heard.** The emulator sounds a CPC's PSG, a Spectrum's speaker and a +2's PSG, and its command line writes them to a WAV file, but no tool here gives it out. What a program plays is read from the writes a `psg` condition gathers, or from a Spectrum's writes to [its ULA's port](conditions.en.md#ports), whose bit 4 is the speaker. *Basis:* missing.

## Machines

**A cpc464 takes no disc.** Nothing here fits it the disc interface the command line's `--drive-b` plugs in, so a release for one on disc is read on a cpc664 or a cpc6128, or from a snapshot. *Basis:* missing.

**A machine keeps the drives it was opened with.** Only `set` plugs a drive in or pulls one out, by writing `drive_connected`. A drive never connected has its fields at zero, so it answers as a drive of one head whose motor is off until the program next writes the motor port. A disc in a drive `set` took off is out of reach of `disc_insert` and `disc_save` until the drive is connected again. *Basis:* missing.

**A disc comes out only as another goes in,** or as a state kept while the drive was empty is restored. *Basis:* missing.

**Nothing reads a disc's tracks or sectors.** `disc_save` writes its image for a client's own tools, and an agent given this server's tools and no others reads a disc through the firmware, as `CAT` does. *Basis:* missing.

**A disc's write-protect tab is set as it goes in, and nowhere else.** `inspect` does not read it. Setting it on a disc the machine has written to, or taking it off, means saving the disc with `disc_save` and putting that image in again. *Basis:* missing.

**Some discs cannot be saved.** A disc that holds a track the extended layout cannot describe, too big for its table or with a sector whose identity mark does not pass before the index, is not written out. Only its machine, the states kept of it and the state files written of those hold it. *Basis:* missing.

**Nothing records.** What any machine writes to tape goes nowhere, as in the emulator, [on a CPC](https://github.com/tulinmola/colophon-emulator/blob/main/docs/limits/cpc.en.md#the-cassette) and [on a Spectrum](https://github.com/tulinmola/colophon-emulator/blob/main/docs/limits/spectrum.en.md#the-tape). A program saved to tape, as a CPC's firmware asks with `Press REC and PLAY then any key:` (SOFT 968, 8.11), is lost, and a CPC's saving runs the motor, so a tape left in its deck plays on beneath it. What a machine holds is kept with `state_keep` or `snapshot_save`. *Basis:* missing.

**A Spectrum's tape that stops itself waits.** A multiload's tape stops between its parts and nothing presses PLAY again, though a state kept before it stopped puts it back playing. No tape is taken out of a deck but by another put in, or by a state kept before it went in. *Basis:* missing.

**Some tapes are refused.** A tape plays only where its blocks play in order, as recorded, and [the emulator's limits](https://github.com/tulinmola/colophon-emulator/blob/main/docs/limits/spectrum.en.md#the-tape) list the blocks and images it refuses. The deck keeps the tape it had, so a release on such a tape is read here only from a snapshot or from another copy. *Basis:* missing.

**A snapshot carries less than the machine.** What each format leaves out is on the emulator's limits, [a CPC's](https://github.com/tulinmola/colophon-emulator/blob/main/docs/limits/cpc.en.md#snapshots) and [a Spectrum's](https://github.com/tulinmola/colophon-emulator/blob/main/docs/limits/spectrum.en.md#snapshots), and which CPC snapshots it refuses, those that keep their memory in chunks among them, on [its snapshot page](https://github.com/tulinmola/colophon-emulator/blob/main/docs/cpc/snapshots.en.md#versions). None keeps the disc controller, the discs or the tape, so a machine read from one finds its deck empty and its controller as at power-on. A state file keeps all of it, for the build that wrote it. *Basis:* missing.

**AMSDOS reads no disc after a CPC's snapshot until `set` puts SPECIFY back.** AMSDOS sets the disc controller up with SPECIFY as the machine starts, and a snapshot loses it. `set` writes `fdc.non_dma` back to `true` for it to read, and `fdc.step_time` to 12000 for it to reach a second track before its wait runs out. SPECIFY also leaves `fdc.head_load_time` 4000 and `fdc.head_unload_time` 32000. *Basis:* missing.

**A CPC read from a snapshot begins its frame again.** Its 6845 is of the type `machine_open` gives, and starts from the top with the Gate Array's interrupt counter and the beam at 0, so its first run by frames ends early, at the 6845's first VSYNC. *Basis:* missing.

**A 48K whose stack pointer is below `&4002` is not saved.** Its `.sna` keeps the program counter in the two bytes below the stack pointer, which would then fall in the ROM. A stack pointer of 0 is saved, since it pushes to the top of the RAM. *Basis:* missing.

**Files are written only where none is.** The only files written are a snapshot, a disc's image, a state file and what a run or a call gathers and counts. No tool writes memory alone; a snapshot and a state file hold the RAM whole. *Basis:* ours.

**A machine written through `set` can stand where no silicon could.** `set` refuses only [what the emulator could not run from](machines.en.md#what-a-machine-holds) and what a machine was built as, so a machine written through its machinery can run on from a state no chip could reach. *Basis:* ours.

**The 6845's types are the emulator's.** Its five types are its type 0 but for [the thirteen differences](https://github.com/tulinmola/colophon-emulator/blob/main/docs/cpc/crtc-types.en.md#the-13-differences), and [what it builds of each](https://github.com/tulinmola/colophon-emulator/blob/main/docs/limits/cpc-video.en.md#the-crtc-types). A type 3 is [a Plus's chip in a computer that was never sold](https://github.com/tulinmola/colophon-emulator/blob/main/docs/cpc/crtc-types.en.md#types-3-and-4). A program that tells one type from another by anything else finds a type 0. *Basis:* ours.

**The type changes a machine from its first frame.** Type 0, where none is given, is a choice: Amstrad fitted 6845s from different makers to the same models. Every type powers on with its registers at 0, where the silicon promises nothing, and counts its own way until the firmware sets them. A program may then reach an instruction at another tick on another type, and one that draws its chances from the timing plays out otherwise. *Basis:* ours.

## States and findings

**A state is kept only when asked.** Nothing keeps one as a machine runs, so a stretch is asked about again from a state kept before it, or from a machine made again by the journal's requests. *Basis:* missing.

**States live in the server's memory.** One outlasts the server only as `state_save` writes it to a file, and the file outlasts only the build that wrote it. What outlasts every build is the journal and the files it names. *Basis:* ours.

**Two builds of uncommitted changes share a name.** A state file is refused by a build of any other name, but two builds of uncommitted changes on the same commits share one. Either reads the other's files, each field where the reading build has a field of that name, and the file refused where it has not, through the checks `set` makes. *Basis:* ours.

**A tape in a state file takes time to stand again.** It is [played again from its start](findings.en.md#state-files) for as long as the pulses it had played, and one that had played more than 268435456 pulses is refused, though `state_save` wrote it. *Basis:* ours.

**Nothing here plays a journal back.** A client makes its requests again itself. A journal names a disc or a tape by its path and its hash, so making the machine again wants the file of that hash at that path. *Basis:* missing.

## The server

**The machines live only as long as the server.** When its input closes they are put away, and nothing of them is kept but the snapshots and state files saved of them and the journals read of them. The next server gives out the same handles again, and the same names to its states. *Basis:* ours.

**One client speaks to one server,** over its standard input and output and nothing else. *Basis:* missing.
