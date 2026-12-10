# Colophon MCP

## Prologue

A book could pass through several hands before it was finished. The text was copied, the rubrics and the pictures were set in, and the copy was often corrected, sometimes against another — by the scribe who made it, or by an older monk.

The [emulator](https://github.com/tulinmola/colophon-emulator) runs the machines of the 8-bit era from the inside, the [debugger](https://github.com/tulinmola/colophon-debugger) is where a person watches one run, and the [archive](https://github.com/tulinmola/colophon-archive) is where what was found is written down. This is where another reader is let in: an agent, which has no eyes on the glass and no fingers on the keys, and so asks the machine for all of it — to run, to stop, to type, to show its picture and what it holds. It asks through the [Model Context Protocol](https://modelcontextprotocol.io), and it may open as many machines at once as its question needs, so that a game's releases for two machines can be read side by side.

What it finds is not the record. A finding is to reach the archive as something the machine can be asked again — the copy it was read from, named by its hash, the build it ran on, and what was done to it and at which tick — and since nothing in the machine consults a clock, the same questions will get the same answers for whoever asks them next.

The protocol will change and the machines will not. That is why the protocol is spoken here, and not in the emulator.

## Using it

Add the server to Claude Code with:

```sh
claude mcp add colophon -- npx -y colophon-mcp
```

[Installing the server](docs/install.en.md) gives the command for other clients, and [Tasks](docs/tasks/index.en.md) shows what an agent asks it.

## Building

You need not build the server to use it: the npm package `colophon-mcp` holds it built for six platforms, with its firmware, as each release here does.

To build it you need:

- Rust through rustup, which fetches the toolchain `rust-toolchain.toml` pins the first time;
- a C compiler;
- libclang, for bindgen to read the emulator's headers with;
- a checkout of [the emulator](https://github.com/tulinmola/colophon-emulator) beside this one, or another named by `EMULATOR_DIR`.

```sh
make                  # build
make test             # the tests
make check            # formatting, linting and the tests
make test-sanitized   # the tests under AddressSanitizer and UBSan
make test-firmware    # the firmware, against the emulator's command line
make test-disassembly # the disassembler, against two disassemblies and a manual made elsewhere
make test-inspector   # the server against the protocol's own Inspector
make figures          # the pages' pictures and diagrams, drawn again from the server's answers
```

Some targets need more:

- **`make check`** needs clang-format and clang-tidy. The check workflow pins the release it runs, because another may format differently or find other things.
- **`make test-sanitized`** needs a C compiler with AddressSanitizer and UBSan.
- **`make test-firmware`** has the emulator fetch its firmware, by the hashes it pins, and the programs it runs, a `.z80` and a `.szx` among them, and build its command line.
- **`make test-disassembly`** has the emulator fetch its firmware too. It fetches SkoolKit, The Complete Spectrum ROM Disassembly and the text of SOFT 968, by the hashes the Makefile pins, and needs curl, tar, sha256sum or shasum, and Python 3.
- **`make test-inspector`** fetches the Inspector through npx, which needs Node 22.23.4, 24.22.1 or 26.12.1, or later in each line.

**Windows on 64-bit ARM.** Microsoft's cl 19.52.37029 at /O2, the level the build asks for, can lose a field set just after its struct is zeroed. A server built with it powers every CPC on without its lower ROM. `CC_aarch64_pc_windows_msvc=clang-cl` has clang-cl compile the C instead, as the release workflow does. It comes with the LLVM that supplies libclang.

## Releasing

A release is cut from a clean, committed tree: one version, then the push.

```sh
make version VERSION=0.2.0   # write 0.2.0, commit it and tag the commit v0.2.0
git push --follow-tags       # push the commit and its tag together
```

`make version` writes the version into `Cargo.toml` and `Cargo.lock`, and into the two pins the install page gives, `colophon-mcp@` and `download/v`. It commits them under the version's name and tags the commit `vX.Y.Z`. It refuses:

- a tree with changes;
- a version not past the one `Cargo.toml` gives;
- an install page that no longer has both pins.

While the version begins with 0, the middle number moves for new work and the last for a fix.

A tag naming the version `Cargo.toml` gives, `v0.1.0` for 0.1.0, starts the release workflow. The workflow:

1. builds the server on each of the six platforms, and runs the tests there, the firmware's among them, against the server it packs;
2. lays the archives' servers out as the npm package, with `npm/assemble.sh`;
3. starts the package through npx on each of the six platforms, and checks its build name;
4. publishes the package, then the archives with their hashes and GitHub's attestations of where each was built.

The package carries `mcpName`, the name the MCP Registry knows a server by, as the registry's [quickstart](https://modelcontextprotocol.io/registry/quickstart) asks. A pull request that changes the workflow, `NOTICE`, the package or `tests/build-name.sh` builds the archives and the package and tests their servers, and publishes nothing.

### Trusted publishing

npm takes the publish from the workflow that the package's settings on npmjs.com name, by [trusted publishing](https://docs.npmjs.com/trusted-publishers). So the repository keeps no npm token, and npm records where the package was built. The package's trusted publisher names this repository and `release.yml`, and allows `npm publish`.

- **The first version.** npm trusts a workflow only with a package that already exists, so 0.1.0 was published by hand, from the release's archives.
- **Setting a publisher.** A trusted publisher newly set on npmjs.com expires, and can no longer be used or edited, unless its first publish comes within two days. So it is set in the two days before the tag that first publishes with it.
- **Allowing the publish.** A trusted publisher newly set allows `npm publish`, which the workflow runs, only when its settings say so.

## Where it stands

An agent can open any machine the emulator's command line names, from power-on, a snapshot or a state file of the server's own. It can run the machine by the frame, the tick or the instruction, and stop, gather and count what it does on the way. It can read, write, search, compare and disassemble its memory, see its monitor and a CPC's memory drawn, type at it, and give it its discs and tapes. It can keep the machine, save it, and read the journal it is made again from.

The server speaks the protocol's revisions 2026-07-28, 2025-11-25 and 2025-06-18. [The server's pages](docs/index.en.md) say what it does, and [its limits](docs/limits.en.md) what it does not. The tools to come wait for the game analyses that ask for them.

## Sources

Every source is cited where the code uses it; this list is the other view, and what each one gives us.

- [Z80 CPU User Manual](https://www.zilog.com/docs/z80/um0080.pdf) (Zilog UM0080) — the processor's instructions, their bytes, timings and mnemonics, and how it halts, takes its interrupts and repeats a block instruction, which grade where a run ends, what a step runs, what a condition matches and captures, and what a listing writes.
- ["Decoding Z80 Opcodes"](http://z80.info/decoding.htm) (Cristian Dinu) — an opcode cut into the fields its tables are read by, which the disassembler decodes by, as the emulator's processor and the debugger's disassembly do.
- [SkoolKit](https://skoolkit.ca) 10.2 (Richard Dymond) — its disassembler, which every opcode the listing reads is held to, and its reference for skool files, by which the tests read The Complete Spectrum ROM Disassembly line by line.
- ["Using the Debugger"](http://www.winape.net/help/debug.html) (WinAPE) — `BRK`, its name for `ED FF`, the mark a program carries to stop a debugger, which the listing writes as colophon-debugger's disassembly does.
- ["Timings"](https://web.archive.org/web/20260721052654/https://cpctech.cpcwiki.de/docs/instrtim.html) (Kevin Thacker's cpctech) — every instruction's measured length on a CPC, in whole microseconds, which grades a CPC's steps.
- ["Snapshot (.SNA) file format"](https://web.archive.org/web/20260721051400/https://cpctech.cpcwiki.de/docs/snapshot.html) (Kevin Thacker's cpctech) — the CPC snapshot's header field by field and its memory from &100, by which the tests write snapshots and read the command line's; and its note 17, on the PSG's selected register, against which they find how a PSG left unselected is saved and read; and the CRTC type a version 3 keeps at &A4, which the tests find left unread.
- ["Extended DiSK image definition"](https://web.archive.org/web/20260212054051/https://cpctech.cpcwiki.de/docs/extdsk.html) (Marco Vieth, Ulrich Doewich and Kevin Thacker, with extensions by John Elliott and Simon Owen) — the disc image's layout, by which the tests write the discs they give a CPC.
- [µPD765A datasheet](https://web.archive.org/web/20250528190912/https://cpctech.cpcwiki.de/docs/upd765a/necfdc.htm) (NEC, as cpctech transcribes it) — SENSE DRIVE STATUS, its ST3's write-protect and READY bits, and RQM, by which the tests read a disc put in write-protected and find one ready 600 ms after it goes in.
- ["Floppy disc controller and Floppy disc drives"](https://web.archive.org/web/20250703015258/https://cpctech.cpcwiki.de/docs/fdc.html) (Kevin Thacker's cpctech) — the controller's main status register at &FB7E and its data register at &FB7F, through which those tests speak to it, and the drive's motor on bit 0 of &FA7E, which one of them turns on.
- [SOFT 968, The Amstrad 6128 Firmware Manual](https://archive.org/details/SOFT968TheAmstrad6128FirmwareManual) — the CPC's firmware entry by entry: its ROMs and their select addresses, the keyboard's key numbers and scanning, the jumpblocks of its three versions and the restarts that read the word after them, and its text, screen, sound and cassette routines with the formats they write. It names a CPC's memories, keys and firmware entries, gives the scanning the typing's pace answers to, gives the server's instructions the entries a client stops at, and gives the tests the routines they call and the tapes they write.
- ["AY-3-8912 PSG"](https://web.archive.org/web/20220626135348/https://cpctech.cpcwiki.de/docs/psg.html) (Kevin Thacker's cpctech) — the PSG's data on the PPI's port A and its function on two bits of port C, and a routine that writes one of its registers, which tests run to grade a `psg` condition and the registers a range follows.
- [AY-3-8910/8912 Programmable Sound Generator Data Manual](https://raw.githubusercontent.com/floooh/emu-info/93d132fc30509f4ff4c147d53b8f92b81999dcc5/gi/GI_AY-3-8910_Feb-1979.pdf) (General Instrument, February 1979) — the top four bits of a PSG address as a chip select matched against 0000, so that an address above 15 selects no register, by which a test grades a `psg` condition.
- [The AY-3-8910, reverse-engineered](https://github.com/lvd2/ay-3-8910_reverse_engineered/tree/cf8d14db0aec5ae86ed4f4e6e67bf14c40a42d77) (deathsoft and lvd) — a model of the chip made from its die, in which an address failing the chip select, or a reset, leaves the chip unselected, taking no write until an address passes, by which a test finds writes from power-on, and after an address above 15, unmatched.
- [MAME's AY-3-8910](https://github.com/mamedev/mame/blob/b2a182f0b761030db051210494ed7c6b7e412eb6/src/devices/sound/ay8910.cpp) (Couriersud) — the envelope set anew at every write to register 13, whatever it writes, which with floooh's tells that a write `changes` leaves out may still restart the envelope.
- [floooh's chips' AY-3-8910](https://github.com/floooh/chips/blob/9e88298ce56319953ac7a43213a1120359f7a3a6/chips/ay38910.h) (Andre Weissflog) — the envelope restarted at every write to register 13, the second implementation beside MAME's.
- ["Tape-Image (.CDT) file format"](https://web.archive.org/web/20260721052615/https://cpctech.cpcwiki.de/docs/cdtcpc.html) (Kevin Thacker's cpctech) — a CPC's tape written as a TZX file, every timing in the Spectrum's T-states, by which the tests write a CPC's records; and the blocks that stop a Spectrum's tape, which an Amstrad's passes over.
- ["8255 PPI"](https://web.archive.org/web/20260721051759/https://cpctech.cpcwiki.de/docs/8255cpc.html) (Kevin Thacker's cpctech) — the cassette's read data on port B's bit 7 and its motor on port C's bit 4, by which a test counts a tape's edges and turns the motor that moves it.
- [MSM82C55A-2 datasheet](https://web.archive.org/web/20240918052821/https://cpctech.cpcwiki.de/docs/datasheet/msm82c55a.pdf) (OKI Semiconductor) — the 8255's control word that sets or resets one bit of port C, and its mode word clearing the ports, by which a test reaches the PSG without an `OUT` to port C.
- [CPC6128 Firmware Source](https://github.com/Bread80/CPC6128-Firmware-Source) (Bread80) — the 6128's firmware unassembled with labels, which the tests' firmware values are read from: where its sound manager, its screen and its 6845 table write, how it pages and walks its ROMs, where TXT OUTPUT takes its character, its messages, LOW JUMP's ROM bits, and EDIT past the main jumpblock.
- [The AMSDOS ROM's disassembly](https://web.archive.org/web/20260721051000/https://cpctech.cpcwiki.de/docs/amsdos.asm) (Kevin Thacker's cpctech) — AMSDOS read instruction by instruction: the deleted file's &E5, the SPECIFY it sends as it starts, its step and settle times, its init, its write-protect message and its motor's wait, which grade a blank disc, a machine read from a snapshot, a disc put in write-protected and one put in meanwhile.
- [CPC6128 User Instructions](https://archive.org/details/amstrad-cpc-6128-user-manual) (Amstrad) — what CAT shows of a disc holding one saved program, and what INKEY returns of a key up, down and down with SHIFT, which grade a disc given and keys held.
- ["Ram management"](https://web.archive.org/web/20260511001355/https://cpctech.cpcwiki.de/docs/rampage.html) (Kevin Thacker's cpctech) — the 6128's RAM configurations, which grade every reading and writing of its second 64K, by address and by location, and the ranges a count keeps apart there.
- ["Expansion ROM Selection"](https://web.archive.org/web/20190604090025/http://cpctech.cpc-live.com/docs/exprom.html) (Kevin Thacker's cpctech) — BASIC selected where a number with no ROM fitted is selected, which grades the ROM a match and a peek name.
- ["Screen memory addressess"](https://web.archive.org/web/20260609083341/https://cpctech.cpcwiki.de/docs/scraddr.html) (Kevin Thacker's cpctech) — the board's rewiring of the 6845's address lines on their way to RAM, by which a screen's video reading finds each byte, and the tests find a CPC's text.
- ["TZX format"](https://worldofspectrum.net/TZXformat.html) v1.20 (Tomaz Kac, Martijn van der Heide and Ramsoft) — the tape format the emulator plays: a .tap's second of pause after each block, a pause of none and block &2A stopping the tape, the turbo block a CPC's records are written in, and timings in a 3.5MHz clock's T-states, by which the tests write tapes, stop them and time a +2's pulses.
- ["Emulator file formats"](https://worldofspectrum.org/faq/reference/formats.htm) (World of Spectrum FAQ) — the 48K and 128K .sna and a .tap's blocks, by which the tests write a Spectrum's snapshots and tapes, read the command line's, and find where a +2 saves each bank.
- [ZX Spectrum BASIC programming](https://worldofspectrum.org/ZXBasicManual/) (Sinclair Research) — the system variables, the attributes, a line of BASIC and BREAK, by which the tests find a Spectrum started on its own firmware, colour its picture, write a program to tape and hold its keys.
- ["The Gate Array"](https://web.archive.org/web/20260710174425/https://www.grimware.org/doku.php/documentations/devices/gatearray) (Grim) — a CPC's ROMs read over the RAM they hide, the register that pages them and sets the mode, how each mode makes pixels of a byte, and the commands that set the inks, which grade memory read as the processor reads it, the ROM or RAM a match names, and the pixels a screen draws.
- ["The Undocumented Z80 Documented"](http://www.z80.info/zip/z80-documented.pdf) (Sean Young) — AF and SP at FFFFh after a reset, which grades a machine read as it stands up; and no interrupt accepted inside a run of DD and FD prefixes, which grades the bytes a chain of them is counted with and where a range ends after one.
- [The protocol's TypeScript SDK](https://github.com/modelcontextprotocol/typescript-sdk/blob/v2.3.1/packages/core-internal/src/shared/protocol.ts#L103) — the 60 seconds its clients wait for an answer by default, which bound how far one request may run a machine.
- [Claude Code's MCP documentation](https://code.claude.com/docs/en/mcp) — the 10000 tokens at which Claude Code warns of an answer and the 50000 characters past which it saves one to a file, which bound what one answer holds; the 4096 characters past which it cuts a server's instructions and a tool's description, 2048 before v2.1.296, to which the tests hold each; that it loads the instructions as a session starts and a tool's definition only when searched for, by which the instructions open with what the tools are for; and `claude mcp add`, by which the installation page gives Claude Code the server.
- [Claude's vision documentation](https://platform.claude.com/docs/en/build-with-claude/vision) — what an image costs and the size past which it is scaled down, which bound how large a picture of memory is drawn.
- [RFC 4648](https://www.rfc-editor.org/rfc/rfc4648) — base 64 and its test vectors, which fix what the base64 crate makes of a picture's bytes.
- [The PNG specification](https://www.w3.org/TR/png-3/), third edition (W3C) — filter type 0 "usually the most effective" for an indexed picture, by which every picture's rows go unfiltered and a client reads its indices with zlib and a walk over its chunks.
- [The Complete Spectrum ROM Disassembly](https://skoolkid.github.io/rom/) (Ian Logan and Frank O'Hara, as SkoolKit gives it) — the 48K ROM read instruction by instruction, which the listing is held to; the five scans KEYBOARD waits before it takes a key again, which the typing's pace answers to; and the routines, tables, keywords and messages the tests stop at, count, search for and capture. Among them is PRINT-A-2 at &15F2, where the server's instructions have a client read what a Spectrum prints, since characters reach it from RST &10 and digits and reports from OUT-CODE.
- [ZX Spectrum +2 manual](https://archive.org/details/sinclair-zx-spectrum-plus-2-manual) (Amstrad) — the bank register at &7FFD, its bits choosing the RAM at &C000 and "ROM 0 (the editor ROM) or ROM 1 (the BASIC ROM)", by which a +2's memories are named and the tests page its banks and its ROMs.
- [Spectrum 128 ROM 0 disassembly](http://www.fruitcake.plus.com/Sinclair/Spectrum128/ROMDisassembly/Spectrum128ROMDisassembly.htm) (Paul Farrow) — RST &28 in the 128's editor ROM taking the address of a ROM 1 routine as the word after it, which a listing gives as instructions.
- ["16K/48K reference"](https://worldofspectrum.org/faq/reference/48kreference.htm) (comp.sys.sinclair FAQ) — the ULA's ports, screen, contention, keyboard rows, speaker and border bits, and what SAVE puts on tape, which grade ports matched, the border shown, keys held and typed, tapes played and bounded, and counts taken while the border is drawn; and LD (nn),HL's two writes in order, which grade a word `when` asks for.
- ["CRTC"](https://web.archive.org/web/20220626145908id_/https://cpctech.cpcwiki.de/docs/crtcnew.html) (Kevin Thacker's cpctech) — the 6845 selected by bit 14 of the port low, a register selected through &BCxx, written through &BDxx and read through &BFxx, which grade what a `crtc` condition matches and what it leaves to `in` and `out`, and the registers a range follows.
- ["I/O port allocation"](https://web.archive.org/web/20220626023021id_/https://cpctech.cpcwiki.de/docs/iopord.html) (Kevin Thacker's cpctech) — several devices selected and accessed at once by one port, which grades a write to the 6845 made by a read the PPI answers.
- [HD6845S datasheet](https://web.archive.org/web/20220626023757id_/https://cpctech.cpcwiki.de/docs/hd6845s/hd6845sp.htm) (Hitachi, as cpctech transcribes it) — the address register's five bits, the eighteen registers they select and nothing at 18 to 31, the light pen's R16 and R17 read only, and R4's seven bits, which bound the registers a `crtc` condition names and grade the bits a register keeps and compares.
- [NIST's SHA-256 examples](https://csrc.nist.gov/CSRC/media/Projects/Cryptographic-Standards-and-Guidelines/documents/examples/SHA256.pdf) — the digests of two messages worked through, which fix what the sha2 crate gives a file's hash.
- ["The Amstrad CPC CRTC Compendium" v1.11](https://shaker.logonsystem.eu/ACCC1.11-EN.pdf) (Longshot / Logon System) — the CPC's frame, clock and interrupts, the 6845 reached through its ports by address alone, its five types numbered as its chapter 4.2 numbers them, how they differ in an OUT's timing and the picture's place, and the line and frame syncs, which grade runs by the frame, `crtc` conditions, `machine_open`'s types, with type 0, which the first CPCs were, where none is given, and a picture whose frames never come. Technical information sourced from the "Amstrad CPC CRTC Compendium" by Longshot (CC BY-NC-ND).
- [MAME's Amstrad CPC driver](https://github.com/mamedev/mame/blob/079ac58c453b09a3ffd8267d1c611b4d2c63795b/src/mame/amstrad/amstrad.cpp) (Kevin Thacker and Barry Rodewald) — the 464, the 664 and the 6128 each built with an HD6845S, a type 0, as a CPC is built when `machine_open` is given no type.
- [CPCEC](http://cngsoft.no-ip.org/cpcec.htm) (Cesar Nicolas-Gonzalez), CPCEC.TXT in cpcec-20261030.zip — its release of 20191117 building a type 1 where it had built a type 0, which tells that the type a CPC is built with unasked is a choice emulators make differently.
- [libspectrum's `timings.c`](https://sourceforge.net/p/fuse-emulator/libspectrum/ci/master/tree/timings.c) (Philip Kendall, Fuse) — the 48K frame, 224 T-states to a line and 312 lines, and the +2's, 228 and 311, which grade a Spectrum run by the frame.
- [The Model Context Protocol specification](https://modelcontextprotocol.io/specification/2026-07-28), revisions 2026-07-28, 2025-11-25 and 2025-06-18 — what a server must answer and how, in each revision, quoted in the tests that grade it; and the instructions a server may give, which "should not duplicate information already in tool descriptions", by which ours hold only what holds across the tools.
- [POSIX.1-2024](https://pubs.opengroup.org/onlinepubs/9799919799/) (The Open Group) — `ulimit -f`, `trap`, `exec` and EFBIG, by which a test makes a run's file fail to be written, and `getcwd`, by which a test expects the path a relative one is answered by.
- [JSON Schema Validation, 2020-12](https://json-schema.org/draft/2020-12/json-schema-validation) — the formats JSON Schema defines, all of them of strings, and none expected of a peer beyond them, by which the schemas name no format.
- [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html) — build metadata, set after a plus and left out of a version's precedence, which carries the commits a build is named for on the package's own version.
- [The MCP Inspector](https://github.com/modelcontextprotocol/inspector) 2.17.0 — the protocol's own client, which the Inspector tier runs against the server in both eras, so that a client this repository did not write agrees with its tests.
- ["Contended memory"](https://sinclair.wiki.zxnet.co.uk/wiki/Contended_memory) (Sinclair Wiki) — the IR pair standing on the bus through an instruction's internal T-states, and charged there, which lets a test make the processor finish before the machine does.
- [`std::path::absolute`](https://doc.rust-lang.org/std/path/fn.absolute.html) and [`std::fs::canonicalize`](https://doc.rust-lang.org/std/fs/fn.canonicalize.html) (Rust's standard library) — a path made absolute without the file system, and a canonical one written in Windows's extended length syntax, by which a test expects the path a relative one is answered by on each platform.
- [The cc crate's `Build::std`](https://docs.rs/cc/1.12.0/cc/struct.Build.html#method.std) 1.12.0 — MSVC having no mode for C99, by which the build asks for C99 of every other compiler.
- Amstrad's permission to distribute its firmware with emulators, given by [Cliff Lawson in 1999](https://worldofspectrum.net/app/themes/wosc-classic/static/legacy/amstrad-roms.txt), and the [answer for Locomotive](https://groups.google.com/g/comp.sys.amstrad.8bit/c/HtpBU2Bzv_U/m/HhNDSU3MksAJ) Howard Fisher of LocoScript Software gave the day after — the terms a release and the npm package carry the firmware under, which `NOTICE` quotes.
- [Connect to local MCP servers](https://modelcontextprotocol.io/docs/develop/connect-local-servers) (the protocol's documentation) — `claude_desktop_config.json`, where it lies and how it names a server, by which the installation page gives Claude Desktop the server.
- [Codex's MCP documentation](https://learn.chatgpt.com/docs/extend/mcp?surface=cli) (OpenAI) — `codex mcp add` and the configuration it writes, by which the installation page gives Codex the server.
- [VS Code's MCP configuration reference](https://code.visualstudio.com/docs/agents/reference/mcp-configuration) — `code --add-mcp` and a workspace's `mcp.json`, by which the installation page gives VS Code the server.
- [Cursor's MCP documentation](https://cursor.com/docs/context/mcp) — the `mcp.json` files it reads and their shape, by which the installation page gives Cursor the server.
- [Zed's MCP documentation](https://zed.dev/docs/ai/mcp) — `context_servers` in its settings, by which the installation page gives Zed the server.
- [Claude Code's cloud environments](https://code.claude.com/docs/en/cloud-environments) — a repository's `.mcp.json` started in a session on that one repository, and the Trusted network reaching `registry.npmjs.org`, by which the installation page puts the server in a cloud session through npx.
- [npm's trusted publishing](https://docs.npmjs.com/trusted-publishers) and [`npm trust`](https://docs.npmjs.com/cli/v12/commands/npm-trust) — a package published from the workflow its settings name, with no token kept and where it was built recorded, by which the release workflow publishes; a publisher trusted only once the package exists, which is why 0.1.0 was published by hand; and a new publisher expiring unless it publishes within two days, and allowing `npm publish` only where its settings say so, which is why the package's is set just before a tag, to allow it.
- [The MCP Registry's quickstart](https://modelcontextprotocol.io/registry/quickstart) — `mcpName`, the name in `package.json` by which the registry matches an npm package to a server, which the package carries.
- [Node.js's `process.execve`](https://nodejs.org/api/process.html#processexecvefile-args-env), [its source](https://github.com/nodejs/node/blob/v24.0.0/lib/internal/process/per_thread.js) and [execve(2)](https://man7.org/linux/man-pages/man2/execve.2.html) — the call by which the package's launcher gives its process to the server, the Node versions that have it and its throwing on Windows, the standard streams it keeps, the abort a failed call gives before Node 26.1.0, and the argv whose first string names the program.

## License

MIT, like the rest of Colophon.
