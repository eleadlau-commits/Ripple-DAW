/* Pd's own editor, driven without its GUI, and Pd's own file writer: what ripple-pd's tests
 * hold the page's patch view (app/web/lite/pd-view.js) to. An edit made in the view must give
 * the text Pd 0.56 writes after the same edit made in Pd. Not built into the browser's Pd.
 *
 * Each edit is the calls Pd's editor makes for it (g_editor.c, g_text.c: BSD-3, Miller Puckette
 * and others): retyping a box selects it, stows its connections (which moves it to the end of
 * the canvas's list) and sets its text; a new box is made as the file loader makes it, at the
 * end; a deleted box goes with its connections; a moved box is displaced. The file is written
 * as binbuf_write() writes it (m_binbuf.c), into memory. */

#include <stdlib.h>
#include <string.h>
#include "m_pd.h"
#include "m_imp.h"
#include "g_canvas.h"
#include "z_libpd.h"
#include "ripple_pd.h"

struct rpd_instance
{
    t_pdinstance *pd;
    void *data;
};

static t_gobj *nth(t_canvas *x, int n)
{
    t_gobj *y = x->gl_list;
    while (y && n--)
        y = y->g_next;
    return y;
}

/* `op` is a Pd message: "retext N words...", "delete N", "move N DX DY", "connect A O B I",
 * "disconnect A O B I", "obj X Y words..." (also "msg", "text", "floatatom ..."), or
 * "param N args..." (a number box's properties, as its dialog sends them). 1 if done. */
int rpd_test_edit(rpd_instance *inst, void *canvas, const char *op)
{
    t_canvas *x = (t_canvas *)canvas;
    t_binbuf *b = binbuf_new();
    t_atom *v;
    int n, ok = 0;
    t_symbol *s;
    libpd_set_instance(inst->pd);
    sys_lock();
    binbuf_text(b, op, strlen(op));
    n = binbuf_getnatom(b);
    v = binbuf_getvec(b);
    if (n < 1 || v[0].a_type != A_SYMBOL)
        goto done;
    s = v[0].a_w.w_symbol;
    if (!x->gl_editor)
        canvas_create_editor(x);
    if (s == gensym("retext") && n >= 2)
    {
        t_gobj *y = nth(x, (int)atom_getfloat(v + 1));
        t_binbuf *t = binbuf_new();
        char *buf;
        int len;
        if (!y || !pd_checkobject(&y->g_pd))
            goto done;
        binbuf_restore(t, n - 2, v + 2);
        binbuf_gettext(t, &buf, &len);
        glist_noselect(x);
        glist_select(x, y);
        canvas_stowconnections(x);
        text_setto((t_text *)y, x, buf, len);
        glist_noselect(x);
        freebytes(buf, len);
        binbuf_free(t);
        ok = 1;
    }
    else if (s == gensym("delete") && n == 2)
    {
        t_gobj *y = nth(x, (int)atom_getfloat(v + 1));
        if (y)
        {
            glist_noselect(x);
            glist_delete(x, y);
            ok = 1;
        }
    }
    else if (s == gensym("move") && n == 4)
    {
        t_gobj *y = nth(x, (int)atom_getfloat(v + 1));
        if (y)
        {
            gobj_displace(y, x, (int)atom_getfloat(v + 2), (int)atom_getfloat(v + 3));
            ok = 1;
        }
    }
    else if (s == gensym("param") && n >= 2)
    {
        t_gobj *y = nth(x, (int)atom_getfloat(v + 1));
        if (y)
        {
            pd_typedmess(&y->g_pd, gensym("param"), n - 2, v + 2);
            ok = 1;
        }
    }
    else
    {
        /* connect, disconnect, obj, msg, text, floatatom: as a file would send them. */
        t_binbuf *t = binbuf_new();
        binbuf_restore(t, n - 1, v + 1);
        pd_typedmess(&x->gl_pd, s, binbuf_getnatom(t), binbuf_getvec(t));
        binbuf_free(t);
        ok = 1;
    }
done:
    binbuf_free(b);
    /* The editor goes now: its link to a GUI frees itself a second later, on the instance's
     * clock (the caller ticks that second away, so the next patch in the instance doesn't). */
    if (x->gl_editor)
        canvas_destroy_editor(x);
    sys_unlock();
    return ok;
}

/* The canvas as Pd writes its file: how many bytes (at most `max` copied into `out`). */
size_t rpd_test_save(rpd_instance *inst, void *canvas, char *out, size_t max)
{
    t_canvas *x = (t_canvas *)canvas;
    t_binbuf *b = binbuf_new();
    t_atom *ap;
    int indx;
    size_t len = 0;
    char buf[MAXPDSTRING + 2];
    t_gotfn saveto;
    libpd_set_instance(inst->pd);
    sys_lock();
    saveto = zgetfn(&x->gl_pd, gensym("saveto"));
    if (saveto)
        (*(void (*)(t_canvas *, t_binbuf *))saveto)(x, b);
    for (ap = binbuf_getvec(b), indx = binbuf_getnatom(b); indx--; ap++)
    {
        size_t k;
        if ((ap->a_type == A_SEMI || ap->a_type == A_COMMA) && len && len <= max && out[len - 1] == ' ')
            len--;
        atom_string(ap, buf, MAXPDSTRING);
        k = strlen(buf);
        buf[k++] = ap->a_type == A_SEMI ? '\n' : ' ';
        if (len + k <= max)
            memcpy(out + len, buf, k);
        len += k;
    }
    binbuf_free(b);
    sys_unlock();
    return len;
}
