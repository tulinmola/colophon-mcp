---
title: Evidence
description: The tiers of tests that hold the server to what these pages say, what each runs against, and what each cannot see.
order: 10
---

A claim on these pages is worth what holds it. Each is held by a test, and the tests come in tiers, each run by a target of the Makefile, from the fast one every change runs to the ones that fetch evidence this repository did not write.

## The tiers

| Target | What it runs | What it holds the server to |
| --- | --- | --- |
| `make check` | Formatting, lints, `make docs-check` and the fast tier | The protocol's sentences, quoted in the tests; the tests' own bytes and expected values |
| `make test-sanitized` | The fast tier's library tests, the C built with AddressSanitizer and UBSan | No undefined behaviour, across a sweep of each field `set` could write at its extremes, both truths and every enumerator |
| `make test-firmware` | The server on the firmware the emulator fetches, and every page's examples | The emulator's command line; values from the firmware's listings; these pages |
| `make test-disassembly` | The disassembler behind `disassemble` | SkoolKit, The Complete Spectrum ROM Disassembly and SOFT 968's text, each fetched and checked by its hash |
| `make test-inspector` | The built server | The protocol's own Inspector, a client this repository did not write |

The fast tier needs no firmware. It stands in for each ROM with zeros of the right size, and writes the few bytes each test runs.

## What each source can show

- **The emulator's command line** is a second program around the same core. A test that holds the server to it shows the server reports what the machine did, never that the machine did it right. Only the firmware tier runs it.
- **A listing or a manual** is held by values copied from it into the test: Bread80's [listing of the 6128's firmware](https://github.com/Bread80/CPC6128-Firmware-Source), SOFT 968, The Complete Spectrum ROM Disassembly, the Compendium and the AMSDOS disassembly. Only the disassembly tier reads its sources as it runs.
- **A twin** is the server held to itself: a gathering to the stops made one at a time, a count to a gathering tallied, a file to the answers. It shows two ways of asking agree, not that either is right.
- **A test's own values** are the ones its author worked out, and agree with the author's mistakes.

## Running

| Claim | Tier | Held against |
| --- | --- | --- |
| A run of 1 frame of one machine is answered before a run of 150 of another asked first, and a CPC is built while another runs | Fast | Its own values |
| A run by frames ends inside the frame interrupt's handler, IFF1 clear, on a 6128 and a 48K | Firmware | Its own values |
| A call runs the ROM or the RAM as the processor reads its address, on a 464 | Fast | Its own values |
| Text typed at the three CPCs and a 48K leaves the screen the command line's typing leaves | Firmware | The command line |
| BASIC answers `PRINT 2+2` with 4, read in each machine's own font, a +2's from 128 BASIC reached through its menu | Firmware | The firmware's own font |
| A key let go is marked released at the second scan after, by KM TEST KEY, on a 6128 | Firmware | SOFT 968 |
| The frames `type` holds a key and lets it go are the command line's | Fast | The command line's source |

## Conditions

| Claim | Tier | Held against |
| --- | --- | --- |
| A gathering is the stops a run makes at each of its matches, on a 6128 and a 48K | Fast | A twin |
| A count is a gathering tallied by place, by address and by `pc` | Fast | A twin |
| A run into a file goes on past where an answer's list would fill, and its lines are what a twin answers | Fast | A twin and the file's hash |
| A count by range folds what a count by address lists, and keeps to its memory | Fast | A twin; its own values |
| A capture is what a stop at its match reads back, before the response to INT and to an NMI | Fast | A twin; its own values |
| `when` stops where a stop and a `peek` find its bytes, on a 48K | Fast | A twin |
| `gather_last` is the tail of a gathering carried through many runs | Fast | A twin |
| An `LDIR` that copies five bytes is five matches, on a 48K | Fast | Its own values |
| A condition by location matches the ROM or the RAM it names, on a 464, a 6128 and a +2 | Fast | Its own values |
| A PSG write is matched at each access to the PPI that leaves it writing, and none after an address above 15, on a 6128 | Fast | Its own values |
| A +2's PSG write on `&FFFD` and `&BFFD` is matched as a CPC's | Fast | Its own values |
| MC SOUND REGISTER writes the PSG where the 6128's listing does; SOUND QUEUE's writes come in the sound manager's order | Firmware | The listing; SOFT 968 |
| A 6845 register is matched where an `OUT` or an `IN A,(n)` writes it; the firmware writes its own table, and MC SCREEN OFFSET where the listing does | Fast, firmware | Its own values; the ROM; the listing |
| TXT OUTPUT is handed each character BASIC prints, in A | Firmware | The listing |
| The 6128's firmware walks its ROMs from 15 down to 1, and runs its interrupt entry from the lower ROM and from its copy in RAM | Firmware | The listing |
| A count by `pc` and by range finds the 48K ROM's routine that clears the screen | Firmware | The Complete Spectrum ROM Disassembly |

## Memory

| Claim | Tier | Held against |
| --- | --- | --- |
| `peek` and `poke` give the location where an address can reach another byte, on a 6128, a 464, a +2 and a 48K | Fast | Its own values |
| Matches and counted places do so on the same four, ranges and captured spans on a 6128 and a 48K | Fast | Its own values |
| `find` finds the places that name three of the 48K ROM's routines, and a keyword, a message and the cassette manager's first word, where the listings put them | Firmware | The Complete Spectrum ROM Disassembly; the listing |
| `find` searches beneath a 6128's lower ROM, its second 64K and a +2's bank 7 by location | Fast | Its own values |
| `compare` finds the bytes the firmware writes for a character where SOFT 968 lays its matrix out | Firmware | The ROM's matrix; SOFT 968 |
| `compare` reads a 6128's RAM alike under RAM configurations 0 and 4, and a +2's bank 7 after bank 0 takes its place | Fast | Its own values |
| A listing by location of either 64K of a 6128 is the processor's own | Fast | A twin listing |
| Each CPC's main jumpblock is listed as its entries, and named as each firmware sets it up | Firmware | The machine's own jumpblocks; SOFT 968 |
| Every instruction of the 48K ROM reads as its disassembly writes it, and every opcode as SkoolKit's, save five kinds of form the player's disassembly names otherwise | Disassembly | The Complete Spectrum ROM Disassembly; SkoolKit |
| Every firmware name has SOFT 968's number, address and spacing, and each version's main jumpblock the entries SOFT 968 gives it | Disassembly | SOFT 968's text |

The disassembly tier holds the functions behind `disassemble`, not its answers.

## Pictures

| Claim | Tier | Held against |
| --- | --- | --- |
| Each machine's monitor shows what the command line's screenshot does | Firmware | The command line |
| A pixel's index is what the machine put on the cable | Fast | Its own values |
| A run whose frames never come ends at its limit, the picture holding what came before | Fast | Its own values |
| `screen` asked for nothing draws what `monitor` shows, in four modes and under three settings of the 6845, on a 464 | Fast | The server's own monitor |

## Machines

| Claim | Tier | Held against |
| --- | --- | --- |
| AMSDOS catalogues a program saved to a blank disc, and the file it came from stays blank, on a 6128 and a 664 | Firmware | The 6128's manual |
| A disc `disc_save` writes is the one `--save-disc` writes after the same typing | Firmware | The command line, byte for byte |
| A tape plays from the tick it goes in, its first edge after the emulator's leader tape; `LOAD ""` reads a program and runs it | Fast, firmware | The emulator's leader; The Complete Spectrum ROM Disassembly |
| A +2 plays the pilot at its own clock, 2197 ticks to a 48K's 2168; 161 edges in 5 frames tell the two apart without pinning either | Fast | The 16K/48K reference; the TZX format |
| Block `&2A` stops the tape only in 48K mode | Fast | The TZX format |
| A 464's tape moves only while its motor turns; `RUN"` loads a binary on every CPC | Fast, firmware | SOFT 968's records |
| A `.z80` and a `.szx` run to where the command line runs them | Firmware | The command line |
| A snapshot saved is the command line's byte for byte, and runs on as there, on a 6128 and a 48K | Firmware | The command line |
| A +2's banks lie where the 128K `.sna` puts them | Fast | The 128K `.sna` |
| A machine saved halted halts again when read, on a 6128, a 48K and a +2 | Fast | Its own values |
| AMSDOS catalogues from a snapshot once `fdc.non_dma` is written back, and saves once the step rate is too | Firmware | The AMSDOS disassembly |
| A 6845's type moves the firmware's interrupts on types 0, 1 and 2, and the picture 16 samples left on types 3 and 4 | Firmware | Its own values; the Compendium |

Every test that runs the command line opens each CPC with a type 0 6845, so the server is held to the command line on type 0 alone.

## States and findings

| Claim | Tier | Held against |
| --- | --- | --- |
| A CPC kept while AMSDOS writes its disc, another kept partway through `RUN"`, and a Spectrum kept partway through `LOAD ""` run on alike from a restore and from a state file in another server | Firmware | A twin |
| A 6128 stood up from its state file finds its disc controller as AMSDOS left it, and keeps its place in the frame | Firmware | A twin |
| A stretch gathered again from a state is the stretch gathered live | Fast | A twin; its own values |
| Two machines stood up from one state file stand alike | Fast | A twin |
| The journal's requests made again make the same machine, and a file of the same hash | Fast | A twin and the file's hash |

## These pages

`make docs-check` holds every page to a paragraph of at most 120 words and a page of at most 5,000, and every link, heading and picture named to be found. The firmware tier sends every page's examples to a server in order, and holds each field an answer shows to what the server answers, and each picture to its image byte for byte. `make figures` writes the pictures again from the server's answers.
