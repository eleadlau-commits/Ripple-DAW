/* Ripple's side of libpd: what crates/ripple-pd/src/ffi.rs calls.
 *
 * Control side (may allocate and lock; one thread at a time, held by ripple-pd's own mutex):
 * init, a new instance, loading a patch from its text, closing it, looking up a receiver.
 * Audio side (no allocation, no lock): a tick of 64 frames, a float to a receiver, MIDI in,
 * and reading the MIDI the patch sent. */
#ifndef RIPPLE_PD_H
#define RIPPLE_PD_H

#include <stddef.h>

#define RPD_BLOCK 64
#define RPD_EVENTS 256
#define RPD_LOG 2048

/* One MIDI message a patch sent ([noteout], [ctlout], [bendout], [touchout],
 * [polytouchout]): `kind` 0 note, 1 control change, 2 pitch bend (b: -8192..8191),
 * 3 channel pressure, 4 polyphonic pressure. */
typedef struct {
    int kind;
    int channel;
    int a;
    int b;
} rpd_event;

typedef struct rpd_instance rpd_instance;

int rpd_init(void);
/* A new instance. Instances are never freed: freeing one renumbers the others and resizes
 * Pd's class tables, which would race with instances that tick (src/pool.rs reuses them). */
rpd_instance *rpd_new(void);
/* Loads a patch from its text (a .pd file's contents) as if opened from `dir`/`name`; the
 * patch's top canvas, or NULL. */
void *rpd_open(rpd_instance *x, const char *text, size_t len, const char *name, const char *dir);
void rpd_close(rpd_instance *x, void *canvas);
/* The receiver named `name` in this instance (a t_symbol), made if new. */
void *rpd_symbol(rpd_instance *x, const char *name);
/* What the patch printed while it loaded (errors), NUL-terminated. */
const char *rpd_log(rpd_instance *x);
void rpd_clear_log(rpd_instance *x);
/* Moves up to `max` bytes of what the patch printed into `buf` (not NUL-terminated): how many.
 * Audio side too (no allocation): what a patch prints while it plays goes to its console. */
size_t rpd_log_take(rpd_instance *x, char *buf, size_t max);

/* Audio side. `in` and `out` are two planar channels of RPD_BLOCK frames each. */
void rpd_tick(rpd_instance *x, const float *in, float *out);
/* Sends `v` to the receiver `sym` (from rpd_symbol): 1 if anything is listening. */
int rpd_float(rpd_instance *x, void *sym, float v);
/* MIDI into the patch ([notein], [ctlin], [bendin], [touchin], [polytouchin]); `kind` as
 * rpd_event's, channel 0..15. */
void rpd_midi_in(rpd_instance *x, int kind, int channel, int a, int b);
/* The MIDI the patch sent since the last call: how many (at most RPD_EVENTS kept). */
int rpd_midi_out(rpd_instance *x, rpd_event *out, int max);
/* Pd's allocator calls made on this thread so far (getbytes, resizebytes, freebytes). */
size_t rpd_allocations(void);
/* Control side, while the pool grows: on (1), the blocks this thread's Pd lets go of (freed or
 * moved by a resize) are kept instead of freed, since an instance ticking on another thread may
 * still read them (a class's table of methods, the list of instances); off (0) stops keeping
 * them. rpd_free_deferred() frees those kept, once no tick that could read them runs. */
void rpd_defer_frees(int on);
void rpd_free_deferred(void);

#endif
