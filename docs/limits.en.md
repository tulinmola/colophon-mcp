---
title: Limits
description: What the server does not do, or does in part, and what that costs an agent, one entry to a limit.
order: 9
---

Every limit of the server is here, one entry each, and a limit that is lifted takes its entry with it. Each entry ends with what it rests on: *missing* where the server lacks what would lift it, *ours* where it is a choice the server made and another would do. The emulator's own limits are on [its pages](https://github.com/tulinmola/colophon-emulator/blob/main/docs/limits/index.en.md), not repeated here.

## Running

**Keys are held for the whole of a run.** Nothing presses or releases a key partway through, so a stretch that needs a key for part of it takes two runs. `step` and `call` take no keys. `set` can write the keyboard's lines, which then stay as written, through a call as through a run. *Basis:* missing.

**Typing keeps the command line's pace.** A program that reads the keyboard only now and then, or throws keys away while it is busy, loses the keys pressed in between. Type at such a program one character at a time, with runs between that stop where it reads the keyboard. *Basis:* ours.

**Typing takes no conditions.** To watch what a character does, type the text before it. Then hold that character's keys through a run with the conditions, for as long as `type` holds a key, since the firmware repeats a key held longer. *Basis:* missing.

**A +2's own keys have no names.** Its cursor keys, DELETE, EDIT and the rest are each held as the two keys of the 48K's matrix that they close: `CAPS` with `6` for the cursor down. Its two joysticks are [wired](https://github.com/tulinmola/colophon-emulator/blob/e2c7278c3ecee3f59b8e43011a8a6e4b02b6fb7c/src/spectrum.h) to the half-rows of 0 to 6 and 1 to 5. So a program reading them reads number keys, which `run` holds in their place. *Basis:* missing.

**A request cannot be taken back.** A client that stops waiting for a run leaves the machine to run all it asked, as the tick in the next answer shows. [The limit on a request](running.en.md#how-far-one-request-goes) keeps that short. *Basis:* missing.

**A program that ends on a `HALT` with interrupts disabled ends its first run there.** The run stops short of the frames asked, so a picture of where the program ended takes a second run. *Basis:* ours.

**`call` waits for its own return and nothing else.** A routine that leaves another way, by jumping out or unwinding the stack beneath it, is left running. So is a routine that has not returned when the call stops: at its frames, at a condition of `until`, or with its gathering or its count full. A later run carries it on. That run stops at its return only if `until` asks for the address the call was made from. *Basis:* ours.

**A called routine that halts with interrupts disabled waits for good.** `set` or a restored state takes the processor past the `HALT`. Another call wakes it for that call's routine only. A processor woken from `HALT` for a routine that has not returned within its call is not halted again. *Basis:* ours.

**`call` leaves R, WZ and Q as they were.** It pushes and jumps from outside the processor, in no time at all, where a `CALL` would have changed them. Only a routine that reads them can tell. *Basis:* ours.

## Conditions

**A condition lasts one request.** Nothing is kept on a machine between requests, so ask again for a stop you want again. *Basis:* missing.

**A count lasts one request.** Nothing joins the places or the ranges that two requests count. For a stretch played with keys that change from one request to the next, the client puts the answers together. *Basis:* missing.

**A byte is tested against one range.** To match every byte except one value, use two conditions, or one where that value is 0 or `&FF`. A single bit takes more ranges the lower it is, and bits 2 to 0 each take more than a list holds. *Basis:* missing.

**`when` tests each byte against one value or none.** It tests a 16-bit value in memory whole. It cannot test a range of values, that a byte differs from a value, a single bit, or bytes that are not within 8 in a row. A condition takes one `when`. So where a program keeps what you test in two places too far apart, test one, and read the other after the stop or capture it. *Basis:* missing.

**No condition asks for a register, the beam or the paging.** A condition cannot ask what a processor's register holds, where the beam is, or which bank or ROM is paged in, except by the location of the byte it matches. Read those from what a gathering lists and captures, or stop and read them. *Basis:* missing.

**A capture reads only the processor and memory.** The processor's values are read one at a time, as the emulator holds them, so HL is `cpu.h` and `cpu.l`. A span starts at an address, a location, SP or PC, so read the bytes where HL or IX points by stopping and reading. The 6845's and the Gate Array's registers are not captured, and a count captures nothing. *Basis:* missing.

**An access is captured at its instruction's end, not at the access.** What the instruction changes after the access is captured as changed, so the registers as the access found them are not seen. Inside an instruction they change in the emulator's own order of working, which no documentation settles. *Basis:* ours.

**Nothing here reads a run's file back.** A client reads it with its own tools. An agent with only this server's tools has only the answer's lists. It reaches ranges past the first 256 only by narrowing the count's conditions and running again from a state kept before. *Basis:* missing.

**A count says how often, not when.** It gives a place's first match, and nothing of when it matched again, in what order or for how long. To time a routine, stop at its start and at its end, and compare the ticks. *Basis:* missing.

**A counted instruction keeps the bytes it first ran with.** An instruction rewritten and run again at the same address is the same place. To see what it held the second time, stop there. *Basis:* ours.

**`gather_last` does not say how many matches it dropped.** A count of the same conditions in the same run says how many there were, unless the count fills and stops the run. *Basis:* missing.

**A port read's byte is never tested.** A CPC holds a read over several ticks, and the processor takes the byte the last of them leaves, but a condition is decided on the first. So an `in` condition matches the port, not what it gives, on every machine. *Basis:* ours.

**A variable kept inside an instruction is never read.** Its bytes are the instruction's operand, so no read of it is matched. Find the instruction holding it with `execute`, and what changes it with `write`. *Basis:* ours.

**A CPC's PSG writes are the emulator's count.** On the board, the PSG is [wired to the PPI's ports A and C](https://web.archive.org/web/20220626135348/https://cpctech.cpcwiki.de/docs/psg.html), not to the processor's bus, so it sees no access to the PPI. That [each access that leaves it writing is a write](conditions/index.en.md#details) is the emulator's choice. A program that leaves WRITE set while it reads the PPI's other ports is matched writing the same byte at every read. *Basis:* ours.

**Only writes to the PSG and the 6845 are conditions.** To find a register being selected or read, watch the chip's ports with `in` and `out`:

- a CPC's PSG through the PPI;
- a +2's PSG at `&FFFD`;
- a 6845's selection on `&BCxx`, as [Conditions](conditions/index.en.md#the-6845) shows, and its reads on `&BFxx`.

*Basis:* missing.

**`changes` sees what a register holds, not what a write does.** A write that leaves a register as it was is no change, whatever the chip does when written. Register 13 of the PSG restarts its envelope at every write, as both [MAME](https://github.com/mamedev/mame/blob/b2a182f0b761030db051210494ed7c6b7e412eb6/src/devices/sound/ay8910.cpp) and [floooh's chips](https://github.com/floooh/chips/blob/9e88298ce56319953ac7a43213a1120359f7a3a6/chips/ay38910.h) have it. So `changes` misses a restart that writes the same shape again. *Basis:* ours.

**What an `IN` gives the 6845 is the emulator's choice.** It is the top half of the port's address. [The Compendium](https://shaker.logonsystem.eu/ACCC1.11-EN.pdf) does not settle it: it says an `IN A,(n)` gives A at a port no other device answers, and that with an `IN A,(C)` "the data on the data bus is sent". A `crtc` match gives what the emulator sent. *Basis:* ours.

**Conditions promise nothing where `set` wrote the emulator's machinery.** `set` can put the processor where the emulator never puts it by itself, such as an INT accepted at an opcode fetch. A run from there does what the emulator does with it. But no condition sees the instruction run there begin, its accesses name no instruction, and they may capture nothing. *Basis:* ours.

## Memory

**No tool writes a ROM.** A ROM is what its file holds, which `machine_open` names by its hash. *Basis:* ours.

**An address alone names a byte only for now.** [A listing, a search by address, a span captured from an address and a program counter](memory/index.en.md#where-an-answer-gives-a-location) give the address only, and the paging may later put another byte there. To name the bytes for good, ask for them by location, or `peek` at the address, which gives the location as it is now. *Basis:* ours.

**`find` keeps to one memory.** By location, a match may run on from one bank of a RAM into the next, which the processor may not reach one after the other. It never runs from one memory into another. No match wraps from the last address searched to the first. *Basis:* ours.

**`find` matches bytes, not instructions.** A relative jump holds no address, so no search for an address finds it, and none finds an address a program works out as it runs. LOW JUMP [takes the top 2 bits of its address for the ROMs it enables](https://github.com/Bread80/CPC6128-Firmware-Source). So a search for an address in the lower ROM misses a LOW JUMP to it with either bit set. *Basis:* ours.

**Text is matched on 7 bits.** Text cannot ask for a byte whose bit 7 is clear, as `bytes` can, and a letter matches only in its own case. *Basis:* ours.

**`compare` sets two moments side by side, and nothing between them.** A byte written and written back between them is not listed. To find which instruction wrote a byte, and when, use a `write` condition. `compare` gives what each side holds, so the client works out whether a byte went up or down, and by how much. *Basis:* ours.

**`compare` reads one memory of one name.** Read what the processor and the chips hold with `inspect`. To compare two states of one machine, restore one of them. To compare a state file, open it first. Another machine is compared only where its locations name what this one's do: a CPC with a CPC, and a Spectrum with its own model. A 48K's `ram &0000` is the processor's `&4000`, but a +2's is bank 0. *Basis:* ours.

**`disassemble` does not tell code from data.** Bytes after a jump or a restart that never returns there are listed as instructions, and so are the bytes a restart takes after it:

- the error code after a Spectrum's `RST &08`;
- the calculator's literals after its `RST &28`;
- the address after a +2's editor ROM's `RST &28`, which ["calls a routine in ROM 1"](http://www.fruitcake.plus.com/Sinclair/Spectrum128/ROMDisassembly/Files/Disassemblies/Spectrum128_ROM0.zip), as Paul Farrow's disassembly has it;
- whatever a program's own restart takes.

Only the word after a CPC's firmware restarts is known. *Basis:* missing.

**A CPC's firmware restart is known by its first 3 bytes.** They are the jump into the high kernel. So a program that keeps the jump but puts its own bytes where it lands, as Aliens does at `&B98A`, has each `RST &08` listed with a word after it all the same. A listing that starts at the word reads it as instructions. *Basis:* ours.

**A listing by location judges a firmware restart by the first 64K's `&0008` and the others.** Under a 6128's RAM configuration 2 with the lower ROM disabled, the processor reads the second 64K there. So a restart may be listed one way by address and another way by location. *Basis:* ours.

**A restart's word is given as it is, and you work out what it says:**

- LOW JUMP's address is the word's low 14 bits, and its top 2 bits are the ROM state.
- SIDE CALL's address is the word's low 14 bits added to `&C000`, and its top 2 bits choose one of four ROMs.
- FAR CALL's routine is at the far address its word points at.
- FIRM JUMP's address is the word itself.

*Basis:* missing.

**A listing by location does not follow the paging.** It reads its memory as it lies, but an address an instruction holds is the processor's. So a listing of a +2's bank 7 writes a relative jump's target as `&1Cxxx`, its offset in the RAM, and a call's as `&Cxxx`. A relative jump out of the memory is written `$` and its distance: `JR $-&10`. *Basis:* ours.

**The only names are a CPC's firmware's, for three jumpblocks.** These go unnamed:

- the low kernel jumpblock below `&0040`, because programs that take the machine over commonly use its restarts for their own;
- the maths entries past the main jumpblock, and the line editor's, which SOFT 968 does not name;
- AMSDOS's own routines;
- every routine of a Spectrum's ROM.

A name says which entry an address is, not what runs there. *Basis:* missing.

**Only an address the instruction gives is named.** An entry reached through a register, as `JP (HL)` reaches one, through a table of addresses, or through FAR CALL's far address goes unnamed. *Basis:* missing.

## Pictures

**`monitor` shows the command line's window.** Nothing of the raster outside it is seen: the sync, the blanking, and whatever a program draws past the window's edge. [The emulator's monitor has no flywheel](https://github.com/tulinmola/colophon-emulator/blob/main/docs/limits/index.en.md#the-parts-every-machine-shares), and a line a short frame never reaches keeps what an earlier pass left there. *Basis:* missing.

**`screen` draws memory in one mode and one palette.** A picture made by changing the mode, the inks or the screen's start partway down a frame, or by writing memory as the beam passes, is shown by `monitor`, not by `screen`. `screen` reads the 6845 as it is when asked, and a program that splits its frame changes it within the frame. *Basis:* missing.

**A base cannot carry R12's bits 3 and 2.** These bits make a row run on past its 2K into the next 16K, as on a screen of 32K. A screen asked for no base reads them from the 6845, and a screen given a base reads as though they were clear. *Basis:* missing.

**Only a CPC's memory is drawn.** `monitor` shows a Spectrum's picture, and nothing draws its memory otherwise. *Basis:* missing.

**A picture is one picture.** Nothing lays several side by side or labels them, marks the beam's progress across memory, or marks what was written lately. An agent asks for each picture and compares them itself, and no tool waits for the picture to change. *Basis:* missing.

**No sound is heard.** The emulator plays a CPC's PSG, a Spectrum's speaker and a +2's PSG, and its command line writes them to a WAV file, but no tool here gives the sound out. Read what a program plays from the writes a `psg` condition gathers, or from a Spectrum's writes to [its ULA's port](conditions/index.en.md#ports), whose bit 4 is the speaker. *Basis:* missing.

## Machines

**A cpc464 takes no disc.** Nothing here fits it the disc interface that the command line's `--drive-b` plugs in. So read a release on disc for a 464 on a cpc664 or a cpc6128, or from a snapshot. *Basis:* missing.

**A machine keeps the drives it was opened with.** Only `set` connects or disconnects a drive, by writing `drive_connected`. A drive never connected has its fields at 0, so it answers as a drive of one head whose motor is off, until the program next writes the motor port. A disc in a drive that `set` disconnected is out of reach of `disc_insert` and `disc_save` until the drive is connected again. *Basis:* missing.

**A disc comes out only when another goes in,** or when a state kept while the drive was empty is restored. *Basis:* missing.

**Nothing reads a disc's tracks or sectors.** `disc_save` writes its image for your own tools. An agent with only this server's tools reads a disc through the firmware, as `CAT` does. *Basis:* missing.

**A disc's write-protect tab is set as it goes in, and nowhere else.** `inspect` does not read it. To set it on a disc the machine has written to, or to clear it, save the disc with `disc_save` and put that image in again. *Basis:* missing.

**Some discs cannot be saved.** A disc with a track the extended layout cannot describe is not written out: a track too big for its table, or with a sector whose identity mark does not pass before the index. Only its machine, the states kept of it, and the state files saved of those hold it. *Basis:* missing.

**Nothing records.** What any machine writes to tape goes nowhere, as in the emulator, [on a CPC](https://github.com/tulinmola/colophon-emulator/blob/main/docs/limits/cpc.en.md#the-cassette) and [on a Spectrum](https://github.com/tulinmola/colophon-emulator/blob/main/docs/limits/spectrum.en.md#the-tape). A program saved to tape is lost, as when a CPC's firmware asks `Press REC and PLAY then any key:` (SOFT 968, 8.11). A CPC's saving runs the motor, so a tape left in its deck plays on beneath it. Keep what a machine holds with `state_keep` or `snapshot_save`. *Basis:* missing.

**A Spectrum's tape that stops itself stays stopped.** A multiload's tape stops between its parts, and nothing presses PLAY again. A state kept before it stopped puts it back playing. A tape comes out of a deck only when another goes in, or when a state kept before it went in is restored. *Basis:* missing.

**Some tapes are refused.** A tape plays only where its blocks play in order, as recorded, and [the emulator's limits](https://github.com/tulinmola/colophon-emulator/blob/main/docs/limits/spectrum.en.md#the-tape) list the blocks and images it refuses. The deck keeps the tape it had. So a release on such a tape can be read here only from a snapshot or from another copy. *Basis:* missing.

**A snapshot holds less than the machine.** What each format leaves out is on the emulator's limits, [a CPC's](https://github.com/tulinmola/colophon-emulator/blob/main/docs/limits/cpc.en.md#snapshots) and [a Spectrum's](https://github.com/tulinmola/colophon-emulator/blob/main/docs/limits/spectrum.en.md#snapshots). The CPC snapshots it refuses, those that keep their memory in chunks among them, are on [its snapshot page](https://github.com/tulinmola/colophon-emulator/blob/main/docs/cpc/snapshots.en.md#versions). No snapshot keeps the disc controller, the discs or the tape. So a machine read from one finds its deck empty and its controller as at power-on. A state file keeps all of it, for the build that wrote it. *Basis:* missing.

**AMSDOS reads no disc after a CPC's snapshot until `set` writes back what SPECIFY set.** AMSDOS sets up the disc controller with its SPECIFY command as the machine starts, and a snapshot loses that. Write `fdc.non_dma` back to `true` for AMSDOS to read, and `fdc.step_time` to 12000 for it to reach a second track before its wait runs out. SPECIFY also leaves `fdc.head_load_time` at 4000 and `fdc.head_unload_time` at 32000. *Basis:* missing.

**A CPC read from a snapshot starts its frame again.** Its 6845 is of the type `machine_open` gives. It starts from the top, with the Gate Array's interrupt counter and the beam at 0. So its first run by frames ends early, at the 6845's first VSYNC. *Basis:* missing.

**A 48K whose stack pointer is below `&4002` is not saved.** Its `.sna` keeps the program counter in the 2 bytes below the stack pointer, which would then be in the ROM. A stack pointer of 0 is saved, since it pushes to the top of the RAM. *Basis:* missing.

**No file is overwritten.** Each tool that writes a file makes a new one: a snapshot, a disc's image, a state file, or what a run or a call gathers and counts. *Basis:* ours.

**No tool saves memory alone to a file.** A snapshot and a state file hold the whole RAM. *Basis:* missing.

**`set` can leave a machine where no chip could be.** `set` refuses only [what the emulator could not run from](machines.en.md#writing-them) and what a machine was opened as. So a machine written through the emulator's machinery can run on from where no chip could be. *Basis:* ours.

**The 6845's types are the emulator's.** Its five types are its type 0 except for [the 13 differences](https://github.com/tulinmola/colophon-emulator/blob/main/docs/cpc/crtc-types.en.md#the-13-differences), and [what it builds of each](https://github.com/tulinmola/colophon-emulator/blob/main/docs/limits/cpc-video.en.md#the-crtc-types). A type 3 is [a Plus's chip in a computer that was never sold](https://github.com/tulinmola/colophon-emulator/blob/main/docs/cpc/crtc-types.en.md#types-3-and-4). A program that tells one type from another by anything else finds a type 0. *Basis:* ours.

**The type changes a machine from its first frame.** Type 0, where none is given, is a choice: Amstrad fitted 6845s from different makers to the same models. Every type powers on with its registers at 0, where the silicon promises nothing, and counts its own way until the firmware sets them. So a program may reach an instruction at another tick on another type, and one that takes its chances from the timing plays out differently. *Basis:* ours.

## States and findings

**A state is kept only when asked.** Nothing keeps one as a machine runs. To ask about a stretch again, start from a state kept before it, or from a machine made again from the journal's requests. *Basis:* missing.

**States live in the server's memory.** A state outlasts the server only if `state_save` writes it to a file, and the file outlasts only the build that wrote it. What outlasts every build is the journal and the files it names. *Basis:* ours.

**Two builds with uncommitted changes can share a name.** A build refuses a state file written by a build of any other name. But two builds of uncommitted changes on the same commits share a name, and either reads the other's files. Each field is read where the reading build has a field of that name, through the checks `set` makes, and the file is refused where it has not. *Basis:* ours.

**Opening a state file plays its tape again.** The tape is [played from its start](findings/index.en.md#state-files) up to the pulse it had reached. A tape that had played more than 268435456 pulses is refused, though `state_save` wrote it. *Basis:* ours.

**Nothing here plays a journal back.** A client makes the requests again itself. A journal names a disc or a tape by its path and its hash, so making the machine again needs the file of that hash at that path. *Basis:* missing.

## The server

**The machines live only as long as the server.** When the server's input closes, its machines are closed. Nothing of them is kept but the snapshots and state files saved of them, and the journals read of them. The next server gives out the same handles again, and the same names to its states. *Basis:* ours.

**One client talks to one server,** over its standard input and output and nothing else. *Basis:* missing.
