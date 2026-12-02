/*
 * mcp.h — the bridge between the core and the server.
 *
 * Whatever has to happen once a tick happens here, in C, and the server
 * crosses into it once a run.
 */
#ifndef COLOPHON_MCP_H
#define COLOPHON_MCP_H

#include <stdbool.h>
#include <stdint.h>

#include "cpc.h"
#include "spectrum.h"
#include "tzx.h"

/* What a run did. */
typedef struct {
  /* The ticks the run took. */
  uint64_t ticks;
  /* The number of frames the monitor retraced during the run. */
  uint32_t frames;
  /* Whether the run ended between instructions with the processor's clock
     running. On a Spectrum the ULA can hold the clock past an instruction's
     end, and the run waits for the hold to end. False only when the run
     ended inside a chain of prefixes. */
  bool settled;
} mcp_run_t;

/* What a condition watches for. */
typedef enum {
  /* An instruction beginning at an address in the range, matched before it
     begins. A halted processor's idle fetches begin none. */
  MCP_EXECUTE,
  /* The program reading a byte of memory in the range as data. The bytes of
     an instruction are not data: its opcodes carry M1, and its operands are
     told apart by z80_reading_operand. */
  MCP_READ,
  /* The processor writing a byte of memory in the range. */
  MCP_WRITE,
  /* The processor reading a port whose address agrees with `first` on the
     bits of `mask`. */
  MCP_IN,
  /* The processor writing such a port. */
  MCP_OUT,
  /* One of a CPC's or a +2's PSG registers written, by its number. */
  MCP_PSG,
  /* One of a CPC's 6845 registers written, by the number its address
     register holds. */
  MCP_CRTC,
} mcp_kind_t;

/* How many kinds mcp_kind_t gives. */
#define MCP_KINDS 7

/* A location is a byte of memory, numbered as the machine holds it, whatever
   address the processor reaches it at: the RAM's bytes from 0, as they stand
   in the RAM, a +2's banks in order, and from MCP_FIRST_ROM_LOCATION the
   ROMs', MCP_ROM_BYTES to a ROM: a CPC's lower ROM, then its upper ROMs by
   their numbers, and a Spectrum's as its chip holds them, a +2's 128 ROM
   before its 48K one. */
#define MCP_FIRST_ROM_LOCATION 0x20000
#define MCP_ROM_BYTES 0x4000

/* The list a condition is given in, which says what its matches do. */
typedef enum {
  /* A match stops the run. */
  MCP_UNTIL,
  /* A match is kept, in the order it happened. */
  MCP_GATHER,
  /* A match is counted, by its kind and its place. */
  MCP_COUNT,
} mcp_list_t;

/* The most bytes a condition's guard compares. */
#define MCP_GUARD_BYTES 8

/* Bytes memory must hold for a condition to match: length bytes from first,
   an address the processor reads them from or, where located, a location,
   each equal to its byte in bytes on the bits set in its mask, a byte in
   bytes holding no bit its mask clears. A guard of no bytes always holds. */
typedef struct {
  uint32_t first;
  bool located;
  uint8_t length;
  uint8_t bytes[MCP_GUARD_BYTES];
  uint8_t masks[MCP_GUARD_BYTES];
} mcp_guard_t;

typedef struct {
  mcp_kind_t kind;
  /* The first address, location or register of the range, or the port. */
  uint32_t first;
  /* The last address, location or register of the range. */
  uint32_t last;
  /* Whether first and last are locations, so that an instruction or an
     access to memory matches by the location it reaches, whatever address
     reaches it. */
  bool located;
  /* The bits of a port's address that its device decodes. */
  uint16_t mask;
  /* The bytes an access matches: from first_value to last_value, 0 to &FF
     for any. An instruction carries none, and is matched as carrying 0. */
  uint8_t first_value;
  uint8_t last_value;
  /* Whether a write matches only where it leaves the byte, or the register,
     holding other than it held. */
  bool changes;
  /* Read as a match is made: before an instruction begins, or once the tick
     that made an access has run. */
  mcp_guard_t when;
  mcp_list_t list;
  /* Whether a match of it, in a list that keeps matches, captures the
     machine: an instruction about to begin as it finds the machine, an access
     as the instruction that made it leaves the machine, before any response
     to an interrupt taken at its end, and an access the response to an
     interrupt makes as the response leaves the machine. */
  bool captures;
} mcp_condition_t;

/* The most bytes of memory one capture holds, the watch's spans together. */
#define MCP_CAPTURED_BYTES 64

/* Where a span of memory starts: at its own address, at the address the
   processor's SP or PC holds as the capture is taken, or at its own
   location. */
typedef enum {
  MCP_START_ADDRESS,
  MCP_START_SP,
  MCP_START_PC,
  MCP_START_LOCATION,
} mcp_start_t;

/* A span of memory captured: where it starts, its first byte's address or
   location where it starts at its own, and how many bytes. One at its own
   address ends at &FFFF or before, and one at its own location in the memory
   that holds it; one at SP or PC runs on past &FFFF to &0000, as the
   processor's addresses do. */
typedef struct {
  mcp_start_t start;
  uint32_t first;
  uint16_t length;
} mcp_span_t;

/* What a match captured: the processor, and the bytes of the watch's spans,
   one span after another, as the processor reads them or, at a location, as
   the memory holds them. */
typedef struct {
  z80_t cpu;
  uint8_t memory[MCP_CAPTURED_BYTES];
} mcp_capture_t;

typedef struct {
  /* The ticks into the run: before an instruction begins, or once the tick
     that put an access on the bus has run. */
  uint64_t tick;
  mcp_kind_t kind;
  /* The address, the port, or the register. */
  uint16_t address;
  /* The location the address reached; the port, or the register, again. */
  uint32_t location;
  /* The byte read or written, a port's as the processor took it, a CPC's PSG
     register's as port A gave it, a +2's as the bus carried it, and a 6845
     register's as the bus carried it; 0 for an instruction. */
  uint8_t value;
  /* Where the instruction that made an access begins, unless the response to
     an interrupt made it, and the location it began at. */
  uint16_t pc;
  uint32_t pc_location;
  bool response;
  uint16_t beam_x;
  uint16_t beam_y;
  /* Whether it matched a condition that stops the run, and one that
     gathers. */
  bool stops;
  bool gathers;
  /* The conditions it matched in the lists that keep it, by their places
     among the watch's conditions, the first as bit 0. */
  uint64_t agreed;
  /* Whether one of those captures, and whether its capture, kept at the
     match's own place among the watch's captures, has been taken. */
  bool captures;
  bool captured;
} mcp_match_t;

/* The bytes of the longest instruction but a chain of prefixes, such as
   DD CB d op, or ED and an opcode with an address after it. */
#define MCP_INSTRUCTION_BYTES 4

/* A place counted, as its first match found it. */
typedef struct {
  mcp_match_t first;
  /* An instruction's bytes, as the processor fetched them that first time:
     its opcodes and its operands, the first MCP_INSTRUCTION_BYTES of one
     longer, as only a chain of prefixes makes one. None for an access. */
  uint8_t bytes[MCP_INSTRUCTION_BYTES];
  uint8_t length;
  /* How many of them, from the first, the processor fetched from locations
     one after another: fewer than length where the instruction runs on into
     memory that does not follow its first byte's, as a block paged in at the
     next 16K may not. */
  uint8_t contiguous;
} mcp_place_t;

/* What a run watches for and what it saw. The caller sets what comes before
 * match_count and zeroes the rest; the run keeps the rest. */
typedef struct {
  /* At most 64 of them, one bit of a match's agreed to each. */
  const mcp_condition_t *conditions;
  uint32_t condition_count;
  /* Where the matches are kept, in the order they happened: as many of the
     first as there is room for, or, where gathers_last, the last, each at
     its number among them modulo room, which is then at least 1. */
  mcp_match_t *matches;
  uint32_t room;
  bool gathers_last;
  /* Unless gathers_last, the run stops at the end of the instruction that
     gathers this many. */
  uint32_t most_gathered;
  /* Where a match that captures keeps what it captured: room captures, each
     at its match's place among the matches; NULL if no condition captures.
     The spans of memory every capture takes, MCP_CAPTURED_BYTES at most
     together. */
  mcp_capture_t *captures;
  const mcp_span_t *spans;
  uint32_t span_count;
  /* Where the matches of the count list are counted, from zero:
     counts_per_kind counts to a kind, by location, port or register, or by
     pc's location where counts_by_pc, for each of the MCP_KINDS kinds in the
     order mcp_kind_t gives them; NULL if the list is empty. counts_per_kind
     is at least mcp_cpc_locations or mcp_spectrum_locations. */
  uint32_t *counts;
  uint32_t counts_per_kind;
  /* Whether an access is counted by where the instruction that made it
     begins, rather than by the location, port or register it reached. The
     response to an interrupt is no instruction, so its accesses are then not
     counted. */
  bool counts_by_pc;
  /* Where the places counted are kept, as many as there is room for, in the
     order each was first matched. */
  mcp_place_t *places;
  uint32_t place_room;
  /* The run stops at the end of the instruction that counts at this many
     places, a place being a kind and a location, a port or a register, or a
     pc's location. */
  uint32_t most_counted;
  /* A call stops the run once the processor stands at return_pc with its
     stack at return_sp, where the routine's own return leaves it. */
  bool calling;
  uint16_t return_pc;
  uint16_t return_sp;

  /* Every match, which may be more than there is room for. */
  uint32_t match_count;
  uint32_t gathered;
  uint32_t counted;
  /* Why the run stopped, if the watch stopped it. */
  bool matched;
  bool full;
  bool returned;

  /* The run's own reckoning, from one tick to the next. */
  bool begun;
  bool responding;
  uint16_t pc;
  uint32_t pc_location;
  /* The location an address reads, or writes, as the machine stands, the
     byte the processor reads there, and the byte a location holds. */
  uint32_t (*locate)(const void *machine, uint16_t address, bool writing);
  uint8_t (*peek)(const void *machine, uint16_t address);
  uint8_t (*peek_location)(const void *machine, uint32_t location);
  const void *machine;
  /* Whether a condition asks for changes, so that the run reads what a write
     can change before each tick and, where the watch sees the tick, after
     it. */
  bool compares;
  /* For each kind, in the order mcp_kind_t gives them, the lists that hold a
     condition of it, a bit to each list in the order mcp_list_t gives them,
     the first as bit 0, so that the run looks no further at what no
     condition can match. */
  uint8_t lists[MCP_KINDS];
  /* The first of the matches still to capture: those of the instruction
     under way, or of the response to an interrupt, which capture at its
     end. */
  uint32_t first_to_capture;
  /* A port read matched and kept, whose byte the processor has yet to take:
     where it is kept. */
  bool port_read_held;
  uint32_t port_read_match;
  /* The place the instruction under way first matched, whose bytes it is
     fetching; NULL unless the instruction first matched its place. */
  mcp_place_t *fetching;
  /* Whether the instruction under way has fetched its first opcode, after
     which one fetched with no prefix pending is an NMI's acknowledge. A run
     that begins unsettled is taken to begin after one: runs end unsettled
     only inside a chain of prefixes, and set writes an NMI's acknowledge in
     as cpu.accepting 1. */
  bool fetched;
} mcp_watch_t;

/* Run until the monitor has retraced this many times or the limit in ticks
 * is reached, then on to the end of the instruction standing there, and
 * through the response to an interrupt taken at its end, to the first fetch
 * of its handler; that may pass the limit, and may cross a retrace that is
 * counted too. A frame is the monitor's, and ends as its retrace sends the
 * beam to the top-left corner. A CPC's frame is whatever its CRTC is
 * programmed to make, and may never end, so there is always a limit. The end
 * of the instruction is waited for only as long as the core's own finishing
 * waits for it, so a chain of prefixes longer than that leaves the run
 * unsettled.
 *
 * A watch, if given, stops the run sooner: before an instruction a stopping
 * condition matches, at the end of the instruction whose access matched one,
 * at the end of the instruction whose match fills the gathering or the
 * count, or once a call has returned; the ends are reached as the run's own
 * end is. The instruction a run begins on is matched only as it begins,
 * since the run that stopped before it has matched it already.
 *
 * A run also stops at the end of a HALT that leaves the processor halted for
 * good, as mcp_z80_halted_for_good tells, watched or not, once the
 * processor has stood anywhere else in the run: one that begins halted so
 * runs as asked, unless an NMI written in from outside wakes it first. */
mcp_run_t mcp_cpc_run(cpc_t *cpc, uint32_t frames, uint64_t limit, mcp_watch_t *watch);
mcp_run_t mcp_spectrum_run(spectrum_t *spectrum, uint32_t frames, uint64_t limit,
                           mcp_watch_t *watch);

/* The location an address reaches, as cpc_remap pages it: an enabled ROM
 * answers reads, a number with no upper ROM fitted selecting ROM 0's socket,
 * and the rest reach the RAM the configuration pages in (colophon-emulator's
 * cpc.c at 7a23101). */
uint32_t mcp_cpc_locate(const cpc_t *cpc, uint16_t address, bool writing);

/* How many locations a CPC's numbering spans: to the end of the highest upper
 * ROM it has fitted, and at least to the end of ROM 0, which a number with
 * none fitted selects. */
uint32_t mcp_cpc_locations(const cpc_t *cpc);

/* The location an address reaches, as spectrum.c's read_memory finds it: the
 * ROM below SPECTRUM_RAM_BASE, which a write reaches and leaves as it was, a
 * +2's second ROM where its bank register's SPECTRUM_BANK_ROM is set, and the
 * RAM above, a 48K's numbered as though 48K were fitted, and a +2's showing
 * bank 5 at 0x4000, bank 2 at 0x8000 and at 0xC000 the bank its register
 * names (colophon-emulator at e2c7278, rom_offset and ram_offset). A write
 * reaches what a read does. */
uint32_t mcp_spectrum_locate(const spectrum_t *spectrum, uint16_t address);

/* How many locations a Spectrum's numbering spans: to the end of its
 * model's ROM. */
uint32_t mcp_spectrum_locations(const spectrum_t *spectrum);

/* The byte a location holds, which is to be one the machine has: in its RAM,
 * or in a ROM it has fitted. */
uint8_t mcp_cpc_peek_location(const cpc_t *cpc, uint32_t location);
uint8_t mcp_spectrum_peek_location(const spectrum_t *spectrum, uint32_t location);

/* The machine a Spectrum's tape is read for: its clock, and the machine
 * itself asked whether it is in 48K mode as a tape reaches block 0x2A. */
tzx_machine mcp_spectrum_tape_machine(const spectrum_t *spectrum);

/* Whether the processor waits on HALT with IFF1 clear, which it does for good
 * on either machine: INT is refused while IFF1 is clear, and neither drives
 * NMI, the only other way out of HALT but a reset, so only an NMI written in
 * from outside wakes it. */
bool mcp_z80_halted_for_good(const z80_t *cpu);

/* Where a span starts as the processor stands: at its own address, or at the
 * one SP or PC holds. */
uint16_t mcp_z80_start(const z80_t *cpu, mcp_start_t start, uint16_t address);

/* Call the routine at this address: push the program counter, as the
 * processor's CALL does, and jump. NULL if called, or a sentence saying why
 * not, the machine left as it stood: the processor is inside an instruction,
 * or the two bytes pushed would not read back where the routine's own return
 * reads them. */
const char *mcp_cpc_call(cpc_t *cpc, uint16_t address);
const char *mcp_spectrum_call(spectrum_t *spectrum, uint16_t address);

/* Run this many instructions, each as a run limited to one tick: on to its
 * end and through the response to an interrupt taken there. A halted
 * processor's instruction is one of the fetches it idles on. Stops at the
 * first that does not settle, as a chain of prefixes does not. */
mcp_run_t mcp_cpc_step(cpc_t *cpc, uint32_t instructions);
mcp_run_t mcp_spectrum_step(spectrum_t *spectrum, uint32_t instructions);

/* Whether the core can run from a machine written from outside: NULL if it
 * can, or a sentence naming the first field it would trust past what that
 * field may hold. The core indexes and sizes by some of its fields without
 * checking them, because nothing it does itself can take them out of range;
 * a write from outside can, and these hold it to the same ranges, hold a CPC
 * to the type of 6845 it was built with and a Spectrum to its model and its
 * ULA's frame, and keep a processor from being held for good. `standing` is
 * the machine as it stands, whose buffers are of the sizes it was handed when
 * it was built. */
const char *mcp_cpc_check(const cpc_t *standing, const cpc_t *written);
const char *mcp_spectrum_check(const spectrum_t *standing, const spectrum_t *written);

/* Whether the core can read and write a disc written from outside: NULL if it
 * can, or a sentence naming the first field it would trust past what that
 * field may hold, as for a machine. Its image is then to be image_length
 * bytes, in a buffer image_capacity long. */
const char *mcp_floppy_check(const floppy_t *written);

/* Stand a Spectrum's ULA at the T-state of the frame its frame_tick names, as
 * anything that places the chip from outside must: its beam counters are
 * derived from that tick (ula.h, ula_seek). */
void mcp_spectrum_seek(spectrum_t *spectrum);

/* The checks of the parts more than one machine has. */
const char *mcp_z80_check(const z80_t *written);
const char *mcp_monitor_check(const monitor_t *standing, const monitor_t *written);
const char *mcp_ay38910_check(const ay38910_t *written);

#endif
