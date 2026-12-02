/*
 * check.c — the bounds the core trusts in the parts machines share.
 */
#include <stddef.h>

#include "mcp.h"

/* z80.c appends an instruction's machine cycles to `cpu->program`, five at
   most, and takes them back out by `program_index`, both counts starting
   from 0 at every instruction's end. A program counted from anywhere else
   can append past the five, so a machine is written only between
   instructions; with both counts at 0, any other field of the processor is
   safe. */
const char *mcp_z80_check(const z80_t *written) {
  if (written->program_length != 0 || written->program_index != 0) {
    return "cpu.program_length and cpu.program_index count the steps of an instruction in "
           "progress; a machine is written only between instructions, so write both as 0";
  }
  return NULL;
}

/* monitor.c draws
   `monitor->framebuffer[(size_t)monitor->beam_y * monitor->width + monitor->beam_x]`
   while the beam is inside width and height, which are the size of the
   framebuffer it was connected to. */
const char *mcp_monitor_check(const monitor_t *standing, const monitor_t *written) {
  if (written->width != standing->width || written->height != standing->height) {
    return "monitor.width and monitor.height are the size of the monitor's framebuffer and cannot "
           "change; write them as they read";
  }
  return NULL;
}

/* ay38910_access: `psg->registers[psg->selected]`, as each machine's held()
   reads it too. */
const char *mcp_ay38910_check(const ay38910_t *written) {
  if (written->selected > 15) {
    return "psg.selected selects one of the 16 registers; write 0 to 15";
  }
  return NULL;
}
