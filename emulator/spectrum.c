/*
 * spectrum.c — a Spectrum, run for the server.
 */
#include <stdbool.h>
#include <stddef.h>

#include "mcp.h"
#include "watch.h"

uint32_t mcp_spectrum_locate(const spectrum_t *spectrum, uint16_t address) {
  uint8_t bank_register = spectrum->bank_register;
  if (address < SPECTRUM_RAM_BASE) {
    uint32_t rom = (bank_register & SPECTRUM_BANK_ROM) ? MCP_ROM_BYTES : 0;
    return MCP_FIRST_ROM_LOCATION + rom + address;
  }
  if (spectrum->model == SPECTRUM_48K) {
    return (uint32_t)address - SPECTRUM_RAM_BASE;
  }
  static const uint8_t fixed_bank[] = {0, 5, 2};
  unsigned window = address / SPECTRUM_BANK_SIZE;
  unsigned bank = window == 3 ? bank_register & SPECTRUM_BANK_PAGE : fixed_bank[window];
  return bank * SPECTRUM_BANK_SIZE + address % SPECTRUM_BANK_SIZE;
}

static uint32_t locate(const void *machine, uint16_t address, bool writing) {
  (void)writing;
  return mcp_spectrum_locate(machine, address);
}

uint32_t mcp_spectrum_locations(const spectrum_t *spectrum) {
  return MCP_FIRST_ROM_LOCATION +
         (spectrum->model == SPECTRUM_PLUS2 ? SPECTRUM_PLUS2_ROM_SIZE : SPECTRUM_48K_ROM_SIZE);
}

uint8_t mcp_spectrum_peek_location(const spectrum_t *spectrum, uint32_t location) {
  return location < MCP_FIRST_ROM_LOCATION ? spectrum->ram[location]
                                           : spectrum->rom[location - MCP_FIRST_ROM_LOCATION];
}

static uint8_t peek_location(const void *machine, uint32_t location) {
  return mcp_spectrum_peek_location(machine, location);
}

static bool answers_about_48k_mode(const void *machine) { return spectrum_in_48k_mode(machine); }

tzx_machine mcp_spectrum_tape_machine(const spectrum_t *spectrum) {
  return (tzx_machine){.rules = TZX_SPECTRUM,
                       .clock_hertz = spectrum_clock_hertz(spectrum),
                       .in_48k_mode = answers_about_48k_mode,
                       .asked = spectrum};
}

static uint8_t peek(const void *machine, uint16_t address) {
  return spectrum_peek(machine, address);
}

/* Whether a write begun at this port reaches one of a +2's PSG registers:
   the board decodes the chip from A15 high and A1 low, and A14
   low makes the access a write to the selected register, which the chip
   takes while it is selected (colophon-emulator's spectrum.c, psg_answers and
   psg_function, and its ay38910.c, ay38910_access, at e2c7278). */
static bool psg_written(const spectrum_t *spectrum, uint16_t port) {
  return spectrum->model == SPECTRUM_PLUS2 && (port & 0xC002) == 0x8000 &&
         spectrum->psg.chip_selected;
}

/* What a tick's write can change, as it stands: the byte at the address on
   the bus, which z80.c's MEM_WRITE_T1 puts there a tick before MEM_WRITE_T2
   writes, a write to the ROM leaving it as it was; and the PSG's selected
   register. */
typedef struct {
  uint8_t memory;
  uint8_t psg;
} held_t;

static held_t held(const spectrum_t *spectrum, uint16_t address) {
  return (held_t){.memory = spectrum_peek(spectrum, address),
                  .psg = spectrum->psg.registers[spectrum->psg.selected]};
}

/* Ticks the machine, unless the watch stops it first. A write to the PSG is
   seen as it begins, where the core writes the chip. */
static bool tick(spectrum_t *spectrum, mcp_run_t *run, mcp_watch_t *watch) {
  if (watch != NULL &&
      mcp_watch_before(watch, &spectrum->cpu, spectrum_instruction_complete(spectrum),
                       &spectrum->monitor, run->ticks)) {
    return false;
  }
  bool retraced_before = spectrum->monitor.frame_retraced;
  uint64_t before = spectrum->pins;
  bool comparing = watch != NULL && watch->compares;
  held_t was = comparing ? held(spectrum, z80_address(before)) : (held_t){0};
  uint64_t pins = spectrum_tick(spectrum);
  run->ticks++;
  if (spectrum->monitor.frame_retraced && !retraced_before) {
    run->frames++;
  }
  if (watch != NULL && mcp_watch_sees(watch, before, pins)) {
    held_t is = comparing ? held(spectrum, z80_address(before)) : was;
    mcp_watch_after(watch, &spectrum->cpu, &spectrum->monitor, before, pins, run->ticks,
                    is.memory != was.memory);
    if (mcp_request_began(before, pins, Z80_IORQ | Z80_WR) &&
        psg_written(spectrum, z80_address(pins))) {
      mcp_watch_register(watch, &spectrum->monitor, run->ticks, MCP_PSG, spectrum->psg.selected,
                         z80_data(pins), is.psg != was.psg);
    }
  }
  return true;
}

/* spectrum_finish_instruction's loop, written out so that its ticks are
   counted, and bounded as it is: longer than the longest instruction, the
   charges it can earn along a line of the picture and an interrupt taken at
   the end of it. */
static void finish(spectrum_t *spectrum, mcp_run_t *run, mcp_watch_t *watch) {
  for (int guard = 0; guard < 256 && !spectrum_instruction_complete(spectrum); guard++) {
    tick(spectrum, run, watch);
  }
  run->settled = spectrum_instruction_complete(spectrum);
  if (watch != NULL && run->settled) {
    mcp_watch_end(watch, &spectrum->cpu, &spectrum->monitor, run->ticks);
  }
}

mcp_run_t mcp_spectrum_run(spectrum_t *spectrum, uint32_t frames, uint64_t limit,
                           mcp_watch_t *watch) {
  mcp_run_t run = {0};
  if (watch != NULL) {
    watch->locate = locate;
    watch->peek = peek;
    watch->peek_location = peek_location;
    watch->machine = spectrum;
    mcp_watch_set_up(watch);
  }
  bool halting_stops = !mcp_z80_halted_for_good(&spectrum->cpu);
  while (run.frames < frames && run.ticks < limit && !mcp_watch_stopping(watch) &&
         !(halting_stops && mcp_z80_halted_for_good(&spectrum->cpu))) {
    if (!tick(spectrum, &run, watch)) {
      run.settled = true;
      return run;
    }
    halting_stops = halting_stops || !mcp_z80_halted_for_good(&spectrum->cpu);
  }
  finish(spectrum, &run, watch);
  return run;
}

mcp_run_t mcp_spectrum_step(spectrum_t *spectrum, uint32_t instructions) {
  mcp_run_t run = {.settled = spectrum_instruction_complete(spectrum)};
  for (uint32_t step = 0; step < instructions; step++) {
    tick(spectrum, &run, NULL);
    finish(spectrum, &run, NULL);
    if (!run.settled) {
      break;
    }
  }
  return run;
}

/* spectrum.c's write_memory lands a byte in the RAM where ram_offset puts it,
   below ram_size, and nowhere else: a 48K's ram_size bytes from
   SPECTRUM_RAM_BASE, and a +2's at every address from there, whatever it
   pages (colophon-emulator at e2c7278). */
static bool reads_back(const spectrum_t *spectrum, uint16_t address) {
  return address >= SPECTRUM_RAM_BASE &&
         (uint32_t)(address - SPECTRUM_RAM_BASE) < spectrum->ram_size;
}

const char *mcp_spectrum_call(spectrum_t *spectrum, uint16_t address) {
  z80_t *cpu = &spectrum->cpu;
  if (!spectrum_instruction_complete(spectrum)) {
    return MCP_INSIDE_AN_INSTRUCTION;
  }
  uint16_t high = (uint16_t)(cpu->sp - 1);
  uint16_t low = (uint16_t)(cpu->sp - 2);
  if (!reads_back(spectrum, high) || !reads_back(spectrum, low)) {
    return "the return address would be pushed into the ROM or past the RAM, where it is lost; "
           "give cpu.sp in values so that the 2 bytes below it are RAM";
  }
  spectrum_poke(spectrum, high, (uint8_t)(cpu->pc >> 8));
  spectrum_poke(spectrum, low, (uint8_t)cpu->pc);
  cpu->sp = low;
  cpu->pc = address;
  return NULL;
}

/* Whether two ULAs run the same frame. Field by field: the struct has room
   between its fields that a copy need not keep. */
static bool same_frame(const ula_frame *a, const ula_frame *b) {
  return a->ticks_per_line == b->ticks_per_line && a->lines_per_frame == b->lines_per_frame &&
         a->ticks_per_frame == b->ticks_per_frame && a->blanking_ticks == b->blanking_ticks &&
         a->line_sync_from == b->line_sync_from && a->line_sync_ticks == b->line_sync_ticks &&
         a->left_border_ticks == b->left_border_ticks &&
         a->first_display_line == b->first_display_line &&
         a->first_contended_tick == b->first_contended_tick &&
         a->interrupt_ticks == b->interrupt_ticks;
}

/* As for a CPC's, at colophon-emulator's e2c7278. */
const char *mcp_spectrum_check(const spectrum_t *standing, const spectrum_t *written) {
  const char *problem = mcp_z80_check(&written->cpu);
  if (problem != NULL) {
    return problem;
  }
  /* spectrum.c's peek, poke and fetch, and the snapshot's copies: RAM is
     reached as far as ram_size says. */
  if (written->ram_size != standing->ram_size) {
    return "ram_size is the size of the machine's RAM and cannot change; write it as it reads";
  }
  /* spectrum_clock_hertz: `models[spectrum->model].clock_hertz`; and only a
     +2 answers its bank register's port (bank_register_answers), whose ROM
     bit rom_offset follows past the 16K ROM a 48K was handed. */
  if (written->model != standing->model) {
    return "model is the model the machine was built as and cannot change; write it as it reads, "
           "or open the other model with machine_open";
  }
  /* rom_offset: `(spectrum->bank_register & SPECTRUM_BANK_ROM) ? address +
     0x4000u : address`, whatever the model, past the end of a 48K's ROM; and
     spectrum_tick latches the register from the bus while
     latching_bank_register is set, whatever the model. */
  if (written->model == SPECTRUM_48K && written->bank_register != 0) {
    return "bank_register is a +2's, and a 48K has none: write 0";
  }
  if (written->model == SPECTRUM_48K && written->latching_bank_register) {
    return "latching_bank_register is a +2's, and a 48K has no bank register to latch: write "
           "false";
  }
  /* Not a bound but for two of its fields, which ula_seek divides by: a frame
     is the ULA's type's, "fixed for the life of the chip" (ula.h). */
  if (!same_frame(&written->ula.frame, &standing->ula.frame)) {
    return "ula.frame is the frame of the ULA the machine was built with and cannot change; write "
           "it as it reads";
  }
  problem = mcp_ay38910_check(&written->psg);
  if (problem != NULL) {
    return problem;
  }
  /* The processor is handed the bus as the last tick left it, with only its
     INT recomputed, and z80.c holds a machine cycle for as long as WAIT is
     on it (`if (pins & Z80_WAIT) {` ... `return pins;`), so a WAIT written
     there would hold the processor for good. Nothing on a Spectrum drives
     WAIT. */
  if ((written->pins & Z80_WAIT) != 0) {
    return "pins has WAIT set, which nothing on a Spectrum drives and which would stop its "
           "processor for good; write pins with bit 31, WAIT, clear";
  }
  return mcp_monitor_check(&standing->monitor, &written->monitor);
}

void mcp_spectrum_seek(spectrum_t *spectrum) { ula_seek(&spectrum->ula, spectrum->ula.frame_tick); }
