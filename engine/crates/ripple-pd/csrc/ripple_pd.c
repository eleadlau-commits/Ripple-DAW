/* Ripple's side of libpd (see ripple_pd.h). Built with Pd's internals visible (PD_INTERNAL),
 * as a multi-instance build (PDINSTANCE, PDTHREADS): every patch runs in its own Pd instance.
 *
 * The audio side takes no lock: libpd_process_float() takes the instance's mutex and the
 * global read lock, and sched_tick() takes the message queue's mutex, so rpd_tick() is
 * libpd's PROCESS loop and Pd's sched_tick() without them (and without polling a GUI). That is
 * safe because ripple-pd never lets two threads touch one instance at once (an instance is
 * loaded on the control side before the engine is given it, and is closed only after the
 * engine gave it back), and never makes a new instance or class while any instance ticks
 * (src/pool.rs). Pd's own message queue is fed only by other threads' pd_queue_mess(), which
 * nothing built here calls.
 *
 * Based on libpd's z_libpd.c (BSD-3, Peter Brinkmann and the libpd team) and Pd's m_sched.c and
 * m_binbuf.c (BSD-3, Miller Puckette and others). */

#include <stdlib.h>
#include <string.h>
#include "m_pd.h"
#include "m_imp.h"
#include "g_canvas.h"
#include "s_stuff.h"
#include "z_libpd.h"
#include "z_hooks.h"
#include "ripple_pd.h"

void dsp_tick(void);
void pd_doloadbang(void);
void bob_tilde_setup(void);
void bonk_tilde_setup(void);
void choice_setup(void);
void fiddle_tilde_setup(void);
void loop_tilde_setup(void);
void lrshift_tilde_setup(void);
void pique_setup(void);
void sigmund_tilde_setup(void);

/* m_sched.c's private clock, mirrored (Pd 0.56: the vendored version). */
struct _clock
{
    double c_settime;
    void *c_owner;
    void (*c_fn)(void *);
    struct _clock *c_next;
    t_float c_unit;
};

#define TIMEUNITPERSECOND (32. * 441. * 1000.)

typedef struct
{
    int n;
    rpd_event ev[RPD_EVENTS];
    size_t loglen;
    char log[RPD_LOG];
    /* The abstractions the patch open now carries (rpd_open): "name.pd" NUL text NUL ...;
     * `nfiles` bytes, or none. */
    char *files;
    size_t nfiles;
} rpd_data;

struct rpd_instance
{
    t_pdinstance *pd;
    rpd_data *data;
};

static rpd_data *data_now(void)
{
    return (rpd_data *)libpd_get_instancedata();
}

static void push(int kind, int channel, int a, int b)
{
    rpd_data *d = data_now();
    if (!d || d->n >= RPD_EVENTS)
        return;
    d->ev[d->n].kind = kind;
    d->ev[d->n].channel = channel;
    d->ev[d->n].a = a;
    d->ev[d->n].b = b;
    d->n++;
}

static void on_note(int ch, int pitch, int vel) { push(0, ch & 15, pitch, vel); }
static void on_cc(int ch, int cc, int v) { push(1, ch & 15, cc, v); }
static void on_bend(int ch, int v) { push(2, ch & 15, v, 0); }
static void on_touch(int ch, int v) { push(3, ch & 15, v, 0); }
static void on_polytouch(int ch, int pitch, int v) { push(4, ch & 15, pitch, v); }

/* What a patch prints goes into its instance's log (kept for its loading errors). */
static void on_print(const char *s)
{
    rpd_data *d = data_now();
    size_t n;
    if (!d)
        return;
    n = strlen(s);
    if (d->loglen + n + 1 >= RPD_LOG)
        n = RPD_LOG - 1 - d->loglen;
    memcpy(d->log + d->loglen, s, n);
    d->loglen += n;
    d->log[d->loglen] = 0;
}

static void drop_print(const char *s) { (void)s; }

/* ---- Abstractions carried with the patch (no folder: Pd finds no files) ----
 *
 * A patch's text may be followed by the abstractions it uses (ripple_pd::patch::split): a NUL,
 * then each file's name and text, each ended by a NUL. rpd_open keeps them with the instance, and
 * a loader of Pd's (sys_register_loader) answers an unknown object `[foo]` with `foo.pd` from
 * them, as Pd's own abstraction loader (s_loader.c sys_do_load_abs, BSD-3) answers it from a
 * folder: it makes a class `foo` whose creator reads the instance's own `foo.pd` each time (Pd's
 * classes are shared by every instance, the files are each patch's own). */

int pd_setloadingabstraction(t_symbol *sym);
void canvas_popabstraction(t_canvas *x);

/* The text of `name` (".pd" added) among the current instance's files, and its length. */
static const char *file_of(const char *name, size_t *len)
{
    rpd_data *d = data_now();
    size_t at = 0, want = strlen(name);
    if (!d || !d->files)
        return 0;
    while (at < d->nfiles)
    {
        const char *n = d->files + at;
        size_t nl = strnlen(n, d->nfiles - at);
        const char *t;
        size_t tl;
        if (at + nl + 1 >= d->nfiles)
            break;
        t = n + nl + 1;
        tl = strnlen(t, d->nfiles - (size_t)(t - d->files));
        if (nl == want + 3 && !strncmp(n, name, want) && !strcmp(n + want, ".pd"))
        {
            *len = tl;
            return t;
        }
        at = (size_t)(t - d->files) + tl + 1;
    }
    return 0;
}

/* Makes an abstraction from the carried file, as m_class.c's do_create_abstraction from a
 * file (BSD-3, Miller Puckette and others). */
static void *carried_abstraction(t_symbol *s, int argc, t_atom *argv)
{
    size_t len = 0;
    const char *text = file_of(s->s_name, &len);
    char name[MAXPDSTRING];
    if (!text)
        pd_error(0, "%s: no such abstraction in the song", s->s_name);
    else if (!pd_setloadingabstraction(s))
    {
        t_pd *was = s__X.s_thing, *bounda = gensym("#A")->s_thing, *boundn = s__N.s_thing;
        t_binbuf *b = binbuf_new();
        int dspstate = canvas_suspend_dsp();
        pd_snprintf(name, MAXPDSTRING, "%s.pd", s->s_name);
        canvas_setargs(argc, argv);
        glob_setfilename(0, gensym(name), canvas_getcurrentdir());
        binbuf_text(b, text, (int)len);
        gensym("#A")->s_thing = 0;
        s__N.s_thing = &pd_canvasmaker;
        binbuf_eval(b, 0, 0, 0);
        if (s__X.s_thing && *s__X.s_thing == canvas_class)
            canvas_initbang((t_canvas *)(s__X.s_thing));
        gensym("#A")->s_thing = bounda;
        s__N.s_thing = boundn;
        glob_setfilename(0, &s_, &s_);
        binbuf_free(b);
        canvas_resume_dsp(dspstate);
        if (s__X.s_thing && was != s__X.s_thing)
            canvas_popabstraction((t_canvas *)(s__X.s_thing));
        else
            s__X.s_thing = was;
        canvas_setargs(0, 0);
        return (pd_this->pd_newest);
    }
    else
        pd_error(0, "%s: can't load abstraction within itself\n", s->s_name);
    pd_this->pd_newest = 0;
    return 0;
}

/* Pd's loaders are asked, folder by folder, for an object it doesn't know. */
static int carried_loader(t_canvas *canvas, const char *classname, const char *path)
{
    size_t len;
    (void)canvas;
    (void)path;
    if (strchr(classname, '/') || !file_of(classname, &len))
        return 0;
    return class_new(gensym(classname), (t_newmethod)carried_abstraction, 0, 0, 0, A_GIMME, 0) != 0;
}

int rpd_init(void)
{
    if (libpd_init() != 0)
        return 0;
    /* The main instance only owns the classes; it never plays. */
    libpd_set_printhook(drop_print);
    sys_register_loader(carried_loader);
    bob_tilde_setup();
    bonk_tilde_setup();
    choice_setup();
    fiddle_tilde_setup();
    loop_tilde_setup();
    lrshift_tilde_setup();
    pique_setup();
    sigmund_tilde_setup();
    return 1;
}

rpd_instance *rpd_new(void)
{
    rpd_instance *x = (rpd_instance *)calloc(1, sizeof(*x));
    t_atom a;
    t_pd *pdobj;
    if (!x)
        return 0;
    x->data = (rpd_data *)calloc(1, sizeof(rpd_data));
    x->pd = libpd_new_instance();
    if (!x->data || !x->pd)
    {
        free(x->data);
        free(x);
        return 0;
    }
    libpd_set_instance(x->pd);
    libpd_set_instancedata(x->data, 0);
    libpd_set_printhook(on_print);
    libpd_set_noteonhook(on_note);
    libpd_set_controlchangehook(on_cc);
    libpd_set_pitchbendhook(on_bend);
    libpd_set_aftertouchhook(on_touch);
    libpd_set_polyaftertouchhook(on_polytouch);
    libpd_init_audio(2, 2, 48000);
    sys_lock();
    SETFLOAT(&a, 1);
    pdobj = gensym("pd")->s_thing;
    if (pdobj)
        pd_typedmess(pdobj, gensym("dsp"), 1, &a);
    sys_unlock();
    return x;
}

void *rpd_open(rpd_instance *x, const char *text, size_t len, const char *name, const char *dir)
{
    t_pd *top = 0, *boundx, *bounda, *boundn;
    t_binbuf *b;
    int dspstate;
    size_t main = strnlen(text, len);
    rpd_data *d = x->data;
    libpd_set_instance(x->pd);
    /* The abstractions after the patch's text, kept for its loading (and any made later). */
    free(d->files);
    d->files = 0;
    d->nfiles = 0;
    if (main + 1 < len && (d->files = (char *)malloc(len - main - 1)))
    {
        memcpy(d->files, text + main + 1, len - main - 1);
        d->nfiles = len - main - 1;
    }
    len = main;
    sys_lock();
    pd_globallock();
    dspstate = canvas_suspend_dsp();
    boundx = s__X.s_thing;
    s__X.s_thing = 0;
    /* binbuf_evalfile(), from the text rather than a file */
    b = binbuf_new();
    glob_setfilename(0, gensym(name), gensym(dir));
    binbuf_text(b, text, (int)len);
    bounda = gensym("#A")->s_thing;
    boundn = s__N.s_thing;
    gensym("#A")->s_thing = 0;
    s__N.s_thing = &pd_canvasmaker;
    binbuf_eval(b, 0, 0, 0);
    if (s__X.s_thing && *s__X.s_thing == canvas_class)
        canvas_initbang((t_canvas *)(s__X.s_thing));
    gensym("#A")->s_thing = bounda;
    s__N.s_thing = boundn;
    glob_setfilename(0, &s_, &s_);
    binbuf_free(b);
    /* glob_evalfile()'s clean-up */
    while ((top != s__X.s_thing) && s__X.s_thing)
    {
        top = s__X.s_thing;
        vmess(top, gensym("pop"), "i", 1);
    }
    if (!sys_noloadbang)
        pd_doloadbang();
    canvas_resume_dsp(dspstate);
    s__X.s_thing = boundx;
    pd_globalunlock();
    sys_unlock();
    return top;
}

void rpd_close(rpd_instance *x, void *canvas)
{
    if (!canvas)
        return;
    libpd_set_instance(x->pd);
    libpd_closefile(canvas);
}

void *rpd_symbol(rpd_instance *x, const char *name)
{
    t_symbol *s;
    libpd_set_instance(x->pd);
    sys_lock();
    s = gensym(name);
    sys_unlock();
    return s;
}

const char *rpd_log(rpd_instance *x)
{
    return x->data->log;
}

void rpd_clear_log(rpd_instance *x)
{
    x->data->loglen = 0;
    x->data->log[0] = 0;
}

size_t rpd_log_take(rpd_instance *x, char *buf, size_t max)
{
    rpd_data *d = x->data;
    size_t n = d->loglen < max ? d->loglen : max;
    if (!n)
        return 0;
    memcpy(buf, d->log, n);
    memmove(d->log, d->log + n, d->loglen - n);
    d->loglen -= n;
    d->log[d->loglen] = 0;
    return n;
}

/* sched_tick() without the message queue (its mutex) or polling a GUI. */
static void tick_now(void)
{
    double next = pd_this->pd_systime +
        ((STUFF->st_schedblocksize / STUFF->st_dacsr) * TIMEUNITPERSECOND);
    while (pd_this->pd_clock_setlist && pd_this->pd_clock_setlist->c_settime < next)
    {
        t_clock *c = pd_this->pd_clock_setlist;
        pd_this->pd_systime = c->c_settime;
        clock_unset(c);
        outlet_setstacklim();
        (*c->c_fn)(c->c_owner);
    }
    pd_this->pd_systime = next;
    dsp_tick();
}

void rpd_tick(rpd_instance *x, const float *in, float *out)
{
    int ch;
    pd_setinstance(x->pd);
    for (ch = 0; ch < 2; ch++)
    {
        int i;
        t_sample *p = STUFF->st_soundin + ch * DEFDACBLKSIZE;
        for (i = 0; i < DEFDACBLKSIZE; i++)
            p[i] = in[ch * RPD_BLOCK + i];
    }
    memset(STUFF->st_soundout, 0, 2 * DEFDACBLKSIZE * sizeof(t_sample));
    tick_now();
    for (ch = 0; ch < 2; ch++)
    {
        int i;
        t_sample *p = STUFF->st_soundout + ch * DEFDACBLKSIZE;
        for (i = 0; i < DEFDACBLKSIZE; i++)
            out[ch * RPD_BLOCK + i] = (float)p[i];
    }
}

int rpd_float(rpd_instance *x, void *sym, float v)
{
    t_symbol *s = (t_symbol *)sym;
    pd_setinstance(x->pd);
    if (!s || !s->s_thing)
        return 0;
    pd_float(s->s_thing, v);
    return 1;
}

static int clamp(int v, int lo, int hi)
{
    return v < lo ? lo : v > hi ? hi : v;
}

void rpd_midi_in(rpd_instance *x, int kind, int channel, int a, int b)
{
    pd_setinstance(x->pd);
    channel = clamp(channel, 0, 15);
    switch (kind)
    {
    case 0: inmidi_noteon(0, channel, clamp(a, 0, 127), clamp(b, 0, 127)); break;
    case 1: inmidi_controlchange(0, channel, clamp(a, 0, 127), clamp(b, 0, 127)); break;
    case 2: inmidi_pitchbend(0, channel, clamp(a + 8192, 0, 16383)); break;
    case 3: inmidi_aftertouch(0, channel, clamp(a, 0, 127)); break;
    case 4: inmidi_polyaftertouch(0, channel, clamp(a, 0, 127), clamp(b, 0, 127)); break;
    default: break;
    }
}

int rpd_midi_out(rpd_instance *x, rpd_event *out, int max)
{
    rpd_data *d = x->data;
    int n = d->n < max ? d->n : max;
    memcpy(out, d->ev, (size_t)n * sizeof(rpd_event));
    d->n = 0;
    return n;
}
