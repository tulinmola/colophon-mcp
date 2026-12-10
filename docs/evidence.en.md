---
title: Evidence
description: The tiers of tests that check the server against what these pages say, what each runs against, and what each cannot see.
order: 10
---

A claim on these pages is worth what checks it. Each is checked by a test. The tests come in tiers, each run by a target of the Makefile, from the fast one that every change runs to the ones that fetch evidence this repository did not write.

## The tiers

| Target | What it runs | What it checks the server against |
| --- | --- | --- |
| `make check` | Formatting, lints, `make docs-check` and the fast tier | The protocol's sentences, quoted in the tests; the tests' own bytes and expected values |
| `make test-sanitized` | The fast tier's library tests, with the C built with AddressSanitizer and UBSan | No undefined behaviour, across a sweep of each field `set` could write: its extremes, both truths and every enumerator |
| `make test-firmware` | The server on the firmware the emulator fetches, and every page's examples | The emulator's command line; values from the firmware's published sources; these pages |
| `make test-disassembly` | The disassembler behind `disassemble` | SkoolKit, The Complete Spectrum ROM Disassembly and SOFT 968's text, each fetched and checked by its hash |
| `make test-inspector` | The built server | The protocol's own Inspector, a client this repository did not write |

The fast tier needs no firmware. It uses zeros of the right size in place of each ROM, and writes the few bytes each test runs.

## What each source can show

- **The emulator's command line** is a second program built around the same emulator. A test that checks the server against it shows that the server reports what the machine did, never that the machine did it right. Only the firmware tier runs it.
- **A published source or a manual** is checked through values copied from it into the test: Bread80's [source of the 6128's firmware](https://github.com/Bread80/CPC6128-Firmware-Source), SOFT 968, The Complete Spectrum ROM Disassembly, the Compendium and the AMSDOS disassembly. Only the disassembly tier reads its sources as it runs.
- **A twin** is the server checked against itself: a gathering against stops made one at a time, a count against a gathering tallied, a file against the answers. It shows that two ways of asking agree, not that either is right.
- **A test's own values** are the ones its author worked out, and they agree with the author's mistakes.

## Running

| Claim | Tier | Checked against |
| --- | --- | --- |
| A run of one frame of one machine is answered before a run of 150 frames of another sent first, and a CPC is opened while another runs | Fast | The test's own values |
| A run by frames ends inside the frame interrupt's handler, with IFF1 clear, on a 6128 and a 48K | Firmware | The test's own values |
| A call runs the ROM or the RAM as the processor reads its address, on a 464 | Fast | The test's own values |
| Text typed at the three CPCs and a 48K leaves the screen that the command line's typing leaves | Firmware | The command line |
| BASIC answers `PRINT 2+2` with 4, read in each machine's own font, a +2's from 128 BASIC reached through its menu | Firmware | The firmware's own font |
| A released key is seen as released at the second scan after, by KM TEST KEY, on a 6128 | Firmware | SOFT 968 |
| The frames `type` presses and releases a key for are the command line's | Fast | The command line's source |

## Conditions

| Claim | Tier | Checked against |
| --- | --- | --- |
| A gathering lists the stops a run makes at each of its matches, on a 6128 and a 48K | Fast | A twin |
| A count is a gathering tallied by place, by address and by `pc` | Fast | A twin |
| A run into a file goes on past where an answer's list would be full, and its lines are what a twin answers | Fast | A twin and the file's hash |
| A count by range combines what a count by address lists, and keeps to its memory | Fast | A twin; the test's own values |
| A capture is what a stop at its match reads back, before the response to INT and to an NMI | Fast | A twin; the test's own values |
| `when` stops where a stop and a `peek` find its bytes, on a 48K | Fast | A twin |
| `gather_last` is the tail of a gathering carried through many runs | Fast | A twin |
| An `LDIR` that copies 5 bytes is five matches, on a 48K | Fast | The test's own values |
| A condition by location matches the ROM or the RAM it names, on a 464, a 6128 and a +2 | Fast | The test's own values |
| A PSG write is matched at each access to the PPI that leaves it writing, and none after an address above 15, on a 6128 | Fast | The test's own values |
| A +2's PSG write on `&FFFD` and `&BFFD` is matched as a CPC's is | Fast | The test's own values |
| MC SOUND REGISTER writes the PSG where the 6128's source does; SOUND QUEUE's writes come in the sound manager's order | Firmware | The source; SOFT 968 |
| A 6845 register is matched where an `OUT` or an `IN A,(n)` writes it; the firmware writes its own table, and MC SCREEN OFFSET writes where the source does | Fast, firmware | The test's own values; the ROM; the source |
| TXT OUTPUT is given each character BASIC prints, in A | Firmware | The source |
| The 6128's firmware walks its ROMs from 15 down to 1, and runs its interrupt entry from the lower ROM and from its copy in RAM | Firmware | The source |
| A count by `pc` and by range finds the 48K ROM's routine that clears the screen | Firmware | The Complete Spectrum ROM Disassembly |

## Memory

| Claim | Tier | Checked against |
| --- | --- | --- |
| `peek` and `poke` give the location where an address can reach another byte, on a 6128, a 464, a +2 and a 48K | Fast | The test's own values |
| Matches and counted places do so on the same four machines, and ranges and captured spans on a 6128 and a 48K | Fast | The test's own values |
| `find` finds the places that name three of the 48K ROM's routines, and a keyword, a message and the cassette manager's first word, where the published sources put them | Firmware | The Complete Spectrum ROM Disassembly; the 6128's source |
| `find` searches beneath a 6128's lower ROM, its second 64K and a +2's bank 7, by location | Fast | The test's own values |
| `compare` finds the bytes the firmware writes for a character where SOFT 968 lays its matrix out | Firmware | The ROM's matrix; SOFT 968 |
| `compare` reads a 6128's RAM alike under RAM configurations 0 and 4, and a +2's bank 7 after bank 0 takes its place | Fast | The test's own values |
| A disassembly by location of either 64K of a 6128 is the processor's own | Fast | A twin disassembly |
| Each CPC's main jumpblock is listed as its entries, and named as each firmware sets it up | Firmware | The machine's own jumpblocks; SOFT 968 |
| Every instruction of the 48K ROM reads as its disassembly writes it, and every opcode as SkoolKit writes it, except five kinds of form [the debugger's disassembly](https://github.com/tulinmola/colophon-debugger/blob/main/docs/disassembly.en.md) names otherwise | Disassembly | The Complete Spectrum ROM Disassembly; SkoolKit |
| Every firmware name has SOFT 968's number, address and spacing, and each version's main jumpblock has the entries SOFT 968 gives it | Disassembly | SOFT 968's text |

The disassembly tier checks the functions behind `disassemble`, not its answers.

## Pictures

| Claim | Tier | Checked against |
| --- | --- | --- |
| Each machine's monitor shows what the command line's screenshot does | Firmware | The command line |
| A pixel's index is what the machine sent to the monitor | Fast | The test's own values |
| A run whose frames never come ends at its limit, the picture keeping what came before | Fast | The test's own values |
| `screen` asked for nothing draws what `monitor` shows, in four modes and under three settings of the 6845, on a 464 | Fast | The server's own monitor |

## Machines

| Claim | Tier | Checked against |
| --- | --- | --- |
| AMSDOS catalogues a program saved to a blank disc, and the file the disc came from stays blank, on a 6128 and a 664 | Firmware | The 6128's manual |
| A disc that `disc_save` writes is the one `--save-disc` writes after the same typing | Firmware | The command line, byte for byte |
| A tape plays from the tick it goes in, its first edge after the emulator's leader tape; `LOAD ""` reads a program and runs it | Fast, firmware | The emulator's leader; The Complete Spectrum ROM Disassembly |
| A +2 plays the pilot at its own clock, 2197 ticks to a 48K's 2168; 161 edges in 5 frames tell the two apart without pinning either | Fast | The 16K/48K reference; the TZX format |
| Block `&2A` stops the tape only in 48K mode | Fast | The TZX format |
| A 464's tape moves only while its motor turns; `RUN"` loads a binary on every CPC | Fast, firmware | SOFT 968's records |
| A `.z80` and a `.szx` run to where the command line runs them | Firmware | The command line |
| A snapshot saved is the command line's, byte for byte, and runs on as there, on a 6128 and a 48K | Firmware | The command line |
| A +2's banks are where the 128K `.sna` puts them | Fast | The 128K `.sna` |
| A machine saved halted halts again when read, on a 6128, a 48K and a +2 | Fast | The test's own values |
| AMSDOS catalogues from a snapshot once `fdc.non_dma` is written back, and saves once the step rate is too | Firmware | The AMSDOS disassembly |
| A 6845's type moves the firmware's interrupts on types 0, 1 and 2, and the picture 16 samples left on types 3 and 4 | Firmware | The test's own values; the Compendium |

Every test that runs the command line opens each CPC with a type 0 6845. So the server is checked against the command line on type 0 only.

## States and findings

| Claim | Tier | Checked against |
| --- | --- | --- |
| A CPC kept while AMSDOS writes its disc, another kept partway through `RUN"`, and a Spectrum kept partway through `LOAD ""` run on alike from a restore and from a state file in another server | Firmware | A twin |
| A 6128 opened from its state file finds its disc controller as AMSDOS left it, and keeps its place in the frame | Firmware | A twin |
| A stretch gathered again from a state is the stretch gathered live | Fast | A twin; the test's own values |
| Two machines opened from one state file are alike | Fast | A twin |
| The journal's requests, made again, make the same machine, and a file of the same hash | Fast | A twin and the file's hash |

## These pages

`make docs-check` checks every page against these rules:

- a sentence of at most 35 words, a paragraph of at most 120 and a page of at most 5,000;
- none of the phrases the pages used to use in place of the tools' verbs;
- every link, heading and picture named can be found.

The firmware tier sends every page's examples to a server in order. It checks each field an answer shows against what the server answers, each picture against its image byte for byte, and each diagram against what the server's answers draw. `make figures` writes the pictures and the diagrams again from the server's answers.
