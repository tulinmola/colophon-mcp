/*
 * watch.c — what a run watches for, the same on either machine.
 */
#include "watch.h"

#include <stddef.h>

static bool agrees(const mcp_condition_t *condition, mcp_kind_t kind, uint16_t address,
                   uint32_t location, uint8_t value, bool changed) {
  if (condition->kind != kind || value < condition->first_value || value > condition->last_value ||
      (condition->changes && !changed)) {
    return false;
  }
  if (kind == MCP_IN || kind == MCP_OUT) {
    return ((address ^ condition->first) & condition->mask) == 0;
  }
  uint32_t reached = condition->located ? location : address;
  return reached >= condition->first && reached <= condition->last;
}

/* The byte memory holds at an offset from an address or a location. */
static uint8_t held_at(const mcp_watch_t *watch, bool located, uint32_t first, uint32_t offset) {
  return located ? watch->peek_location(watch->machine, first + offset)
                 : watch->peek(watch->machine, (uint16_t)(first + offset));
}

static bool holds(const mcp_watch_t *watch, const mcp_guard_t *guard) {
  for (uint32_t offset = 0; offset < guard->length; offset++) {
    uint8_t byte = held_at(watch, guard->located, guard->first, offset);
    if ((byte & guard->masks[offset]) != guard->bytes[offset]) {
      return false;
    }
  }
  return true;
}

/* Where the match counted as this one is kept, if below room. */
static uint32_t kept_at(const mcp_watch_t *watch, uint32_t match) {
  return watch->gathers_last ? match % watch->room : match;
}

/* Counts a place matched, keeps it as it is first matched, and fills the
   count at its last new place. An instruction is counted only as it begins,
   where the pc is its own address. */
static void count(mcp_watch_t *watch, const mcp_match_t *match) {
  uint32_t place = watch->counts_by_pc ? match->pc_location : match->location;
  uint32_t *counted = &watch->counts[(uint32_t)match->kind * watch->counts_per_kind + place];
  if (*counted == 0) {
    if (watch->counted < watch->place_room) {
      mcp_place_t *kept = &watch->places[watch->counted];
      *kept = (mcp_place_t){.first = *match};
      if (match->kind == MCP_EXECUTE) {
        watch->fetching = kept;
      }
    }
    if (++watch->counted >= watch->most_counted) {
      watch->full = true;
    }
  }
  (*counted)++;
}

/* Keeps what was seen if a condition of the lists allowed matches it. A
   match is counted where it may be gathered. */
static void see(mcp_watch_t *watch, const monitor_t *monitor, uint64_t tick, mcp_kind_t kind,
                uint16_t address, uint8_t value, bool changed, bool may_stop, bool may_gather) {
  uint8_t allowed = (uint8_t)((may_stop ? 1U << MCP_UNTIL : 0U) |
                              (may_gather ? 1U << MCP_GATHER | 1U << MCP_COUNT : 0U));
  if ((watch->lists[kind] & allowed) == 0) {
    return;
  }
  bool memory = kind == MCP_EXECUTE || kind == MCP_READ || kind == MCP_WRITE;
  uint32_t location = memory ? watch->locate(watch->machine, address, kind == MCP_WRITE) : address;
  bool stops = false;
  bool gathers = false;
  bool counts = false;
  uint64_t agreed = 0;
  bool captures = false;
  for (uint32_t index = 0; index < watch->condition_count; index++) {
    const mcp_condition_t *condition = &watch->conditions[index];
    if (agrees(condition, kind, address, location, value, changed) &&
        holds(watch, &condition->when)) {
      bool stopping = condition->list == MCP_UNTIL && may_stop;
      bool gathering = condition->list == MCP_GATHER && may_gather;
      stops |= stopping;
      gathers |= gathering;
      counts |= condition->list == MCP_COUNT && may_gather;
      if (stopping || gathering) {
        agreed |= (uint64_t)1 << index;
        captures |= condition->captures;
      }
    }
  }
  mcp_match_t match = {
      .tick = tick,
      .kind = kind,
      .address = address,
      .location = location,
      .value = value,
      .pc = watch->pc,
      .pc_location = watch->pc_location,
      .response = kind != MCP_EXECUTE && watch->responding,
      .beam_x = monitor->beam_x,
      .beam_y = monitor->beam_y,
      .stops = stops,
      .gathers = gathers,
      .agreed = agreed,
      .captures = captures,
  };
  if (counts && !(watch->counts_by_pc && match.response)) {
    count(watch, &match);
  }
  if (!stops && !gathers) {
    return;
  }
  uint32_t slot = kept_at(watch, watch->match_count);
  if (slot < watch->room) {
    watch->matches[slot] = match;
  }
  watch->match_count++;
  watch->matched |= stops;
  if (gathers && ++watch->gathered >= watch->most_gathered && !watch->gathers_last) {
    watch->full = true;
  }
}

/* Captures the machine for each match made since the last capture that is to
   capture it. The machine stands at the end of the instruction or the
   response that made them, or before the instruction about to begin. */
static void capture(mcp_watch_t *watch, const z80_t *cpu) {
  for (uint32_t number = watch->first_to_capture; number < watch->match_count; number++) {
    uint32_t slot = kept_at(watch, number);
    if (slot >= watch->room || !watch->matches[slot].captures) {
      continue;
    }
    mcp_capture_t *kept = &watch->captures[slot];
    kept->cpu = *cpu;
    uint32_t byte = 0;
    for (uint32_t index = 0; index < watch->span_count; index++) {
      const mcp_span_t *span = &watch->spans[index];
      bool located = span->start == MCP_START_LOCATION;
      uint32_t first =
          located ? span->first : mcp_z80_start(cpu, span->start, (uint16_t)span->first);
      for (uint32_t offset = 0; offset < span->length; offset++) {
        kept->memory[byte++] = held_at(watch, located, first, offset);
      }
    }
    watch->matches[slot].captured = true;
  }
  watch->first_to_capture = watch->match_count;
}

/* A byte of the instruction under way, kept where it was first matched. */
static void fetch(mcp_watch_t *watch, uint16_t address, uint8_t value) {
  mcp_place_t *place = watch->fetching;
  if (place == NULL || place->length >= MCP_INSTRUCTION_BYTES) {
    return;
  }
  if (place->contiguous == place->length &&
      watch->locate(watch->machine, address, false) == place->first.location + place->length) {
    place->contiguous++;
  }
  place->bytes[place->length++] = value;
}

/* At an instruction the run has come to: whether it stops before it. */
static bool arrived(mcp_watch_t *watch, const z80_t *cpu, const monitor_t *monitor, uint64_t tick) {
  if (!cpu->halted) {
    see(watch, monitor, tick, MCP_EXECUTE, cpu->pc, 0, false, true, false);
  }
  if (watch->calling && cpu->pc == watch->return_pc && cpu->sp == watch->return_sp) {
    watch->returned = true;
  }
  return watch->matched || watch->returned;
}

/* At the instruction under way: where it begins, and in which memory, before
   it can page another in. */
static void began(mcp_watch_t *watch, const z80_t *cpu) {
  watch->pc = cpu->pc;
  watch->pc_location = watch->locate(watch->machine, cpu->pc, false);
}

bool mcp_watch_before(mcp_watch_t *watch, const z80_t *cpu, bool settled, const monitor_t *monitor,
                      uint64_t tick) {
  bool first = !watch->begun;
  watch->begun = true;
  if (!settled) {
    if (first) {
      began(watch, cpu);
      watch->fetched = true;
    }
    /* The response to INT begins with its acknowledge, at the end of the
       instruction, whose matches capture there; the response to an NMI,
       which neither machine drives but set may write in, is told by
       mcp_watch_after. */
    if (z80_next_cycle(cpu) == Z80_CYCLE_INTERRUPT) {
      capture(watch, cpu);
      watch->responding = true;
    }
    return false;
  }
  began(watch, cpu);
  watch->responding = false;
  watch->fetching = NULL;
  watch->fetched = false;
  if (!first && arrived(watch, cpu, monitor, tick)) {
    capture(watch, cpu);
    return true;
  }
  if (!cpu->halted) {
    see(watch, monitor, tick, MCP_EXECUTE, cpu->pc, 0, false, false, true);
  }
  capture(watch, cpu);
  return false;
}

void mcp_watch_set_up(mcp_watch_t *watch) {
  for (uint32_t index = 0; index < watch->condition_count; index++) {
    const mcp_condition_t *condition = &watch->conditions[index];
    watch->compares |= condition->changes;
    watch->lists[condition->kind] |= (uint8_t)(1U << condition->list);
  }
}

/* A request is seen as it first reaches the bus: a machine whose board holds
   the processor's clock or WAIT keeps it there for more than one tick. The
   processor takes a port read's byte on the tick after the last that shows
   the request (z80.c's IO_READ_T4), and a port answers again until then: a
   CPC's on every tick WAIT holds the read, the last answer staying on the bus
   for that tick (its cpc_tick), and a Spectrum's on that tick itself (its
   spectrum_tick; colophon-emulator at e2c7278). So a port read matched is
   given each tick's byte until the processor has taken one; memory answers
   the same byte throughout. */
void mcp_watch_after(mcp_watch_t *watch, const z80_t *cpu, const monitor_t *monitor,
                     uint64_t before, uint64_t pins, uint64_t tick, bool changed) {
  uint16_t address = z80_address(pins);
  uint8_t value = z80_data(pins);
  if (watch->port_read_held) {
    watch->matches[watch->port_read_match].value = value;
    watch->port_read_held = (pins & (Z80_IORQ | Z80_RD)) == (Z80_IORQ | Z80_RD);
  }
  bool opcode = (pins & Z80_M1) != 0;
  if (mcp_request_began(before, pins, Z80_MREQ | Z80_RD)) {
    if (opcode && watch->fetched && cpu->prefix == 0) {
      /* An instruction's opcodes after its first are fetched with a prefix
         pending, since a prefix has not finished until the instruction it
         modifies has run (z80.h), so this is the response to an NMI, whose
         acknowledge "is an ordinary opcode fetch whose byte is discarded"
         (z80.c, on z80_t.accepting). The instruction before it has ended,
         and the acknowledge moves no register before its third tick, where
         R counts (z80.c, M1_T3), though the processor samples INT and NMI
         on each, so what that instruction, or the response to an INT before
         it, matched captures here. */
      capture(watch, cpu);
      watch->responding = true;
    } else if (opcode || z80_reading_operand(cpu)) {
      watch->fetched |= opcode;
      fetch(watch, address, value);
    } else {
      see(watch, monitor, tick, MCP_READ, address, value, false, true, true);
    }
  } else if (mcp_request_began(before, pins, Z80_MREQ | Z80_WR)) {
    see(watch, monitor, tick, MCP_WRITE, address, value, changed, true, true);
  } else if (mcp_request_began(before, pins, Z80_IORQ | Z80_RD)) {
    uint32_t match = watch->match_count;
    uint32_t slot = kept_at(watch, match);
    see(watch, monitor, tick, MCP_IN, address, value, false, true, true);
    watch->port_read_held = watch->match_count > match && slot < watch->room;
    watch->port_read_match = slot;
  } else if (mcp_request_began(before, pins, Z80_IORQ | Z80_WR)) {
    see(watch, monitor, tick, MCP_OUT, address, value, false, true, true);
  }
}

void mcp_watch_register(mcp_watch_t *watch, const monitor_t *monitor, uint64_t tick,
                        mcp_kind_t kind, uint8_t number, uint8_t value, bool changed) {
  see(watch, monitor, tick, kind, number, value, changed, true, true);
}

void mcp_watch_end(mcp_watch_t *watch, const z80_t *cpu, const monitor_t *monitor, uint64_t tick) {
  if (watch->begun) {
    arrived(watch, cpu, monitor, tick);
  }
  capture(watch, cpu);
}

bool mcp_z80_halted_for_good(const z80_t *cpu) { return cpu->halted && !cpu->iff1; }

uint16_t mcp_z80_start(const z80_t *cpu, mcp_start_t start, uint16_t address) {
  return start == MCP_START_SP ? cpu->sp : start == MCP_START_PC ? cpu->pc : address;
}

bool mcp_watch_stopping(const mcp_watch_t *watch) {
  return watch != NULL && (watch->matched || watch->full || watch->returned);
}
