/* A CPC built and run with the core alone, no Rust and no bridge: what a
   compiler makes of cpc_init and the first instructions from the lower ROM. */
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>

#include "cpc.h"

static uint8_t ram[0x10000];
static uint8_t rom[0x4000];

int main(void) {
  /* NOP; LD BC,&1234; HALT */
  const uint8_t program[] = {0x00, 0x01, 0x34, 0x12, 0x76};
  for (size_t index = 0; index < sizeof program; index++) {
    rom[index] = program[index];
  }
  cpc_t *cpc = calloc(1, sizeof *cpc);
  if (cpc == NULL) {
    return 2;
  }
  cpc_init(cpc, ram, sizeof ram, rom, 0);
  printf("sizeof(cpc_t) %zu; offsets: gate_array %zu, lower_rom %zu, read_page %zu\n",
         sizeof(cpc_t), offsetof(cpc_t, gate_array), offsetof(cpc_t, lower_rom),
         offsetof(cpc_t, read_page));
  bool enabled = cpc->gate_array.lower_rom_enabled;
  bool mapped = cpc->read_page[0] == rom;
  printf("after cpc_init: lower_rom_enabled %d; read_page[0] is the ROM %d, the RAM %d\n", enabled,
         mapped, cpc->read_page[0] == ram);
  long ticks = 0;
  while (!cpc->cpu.halted && ticks < 1000) {
    cpc_tick(cpc);
    ticks++;
  }
  printf("halted %d after %ld ticks; PC &%04X, BC &%02X%02X\n", cpc->cpu.halted, ticks, cpc->cpu.pc,
         cpc->cpu.b, cpc->cpu.c);
  bool right = enabled && mapped && cpc->cpu.halted && cpc->cpu.pc == 5 && cpc->cpu.b == 0x12 &&
               cpc->cpu.c == 0x34;
  puts(right ? "RIGHT: the ROM ran, as on every other platform"
             : "WRONG: not what every other platform does");
  return right ? 0 : 1;
}
