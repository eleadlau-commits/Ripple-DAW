/* Pd's allocator (in place of Pd's m_memory.c, from which it is derived: BSD-3, Miller
 * Puckette), counting its calls per thread so the engine's real-time tests, and a patch's
 * console, see any allocation a patch makes on the audio thread (rpd_allocations).
 *
 * While the pool of instances grows (src/pool.rs) the blocks Pd lets go of on the growing
 * thread are kept, not freed (rpd_defer_frees): making an instance moves every class's table
 * of methods with resizebytes(), and an instance ticking on another thread at that moment may
 * still be reading the old table. They are freed once no tick is running (rpd_free_deferred). */
#include <stdlib.h>
#include <string.h>
#include "m_pd.h"
#include "ripple_pd.h"

#ifdef _MSC_VER
#define RPD_THREAD __declspec(thread)
#else
#define RPD_THREAD __thread
#endif

/* A release fence: what was written before (a moved table's contents) is seen by any thread
 * that sees what is written after (the table's new address, stored by Pd as resizebytes()
 * returns). A tick reads through that address, so the address dependency orders its side. On
 * x86 stores are already seen in order; on ARM it is a barrier. */
#if defined(_MSC_VER)
#include <intrin.h>
#if defined(_M_ARM64) || defined(_M_ARM)
#define RPD_RELEASE() __dmb(_ARM64_BARRIER_ISH)
#else
#define RPD_RELEASE() _ReadWriteBarrier()
#endif
#else
#define RPD_RELEASE() __atomic_thread_fence(__ATOMIC_RELEASE)
#endif

static RPD_THREAD size_t calls;
static RPD_THREAD int deferring;
/* The kept blocks: only the control side touches these (under ripple-pd's control lock). */
static void **kept;
static size_t nkept, maxkept;

size_t rpd_allocations(void)
{
    return calls;
}

void rpd_defer_frees(int on)
{
    deferring = on;
}

void rpd_free_deferred(void)
{
    size_t i;
    for (i = 0; i < nkept; i++)
        free(kept[i]);
    nkept = 0;
}

static void keep(void *p)
{
    if (!p)
        return;
    if (nkept == maxkept)
    {
        size_t n = maxkept ? 2 * maxkept : 256;
        void **k = (void **)realloc(kept, n * sizeof(*kept));
        if (!k)
        {
            /* Out of memory: losing the block is safer than freeing it under a reader. */
            return;
        }
        kept = k;
        maxkept = n;
    }
    kept[nkept++] = p;
}

void *getbytes(size_t nbytes)
{
    void *ret;
    calls++;
    if (nbytes < 1)
        nbytes = 1;
    ret = calloc(nbytes, 1);
    if (!ret)
        post("pd: getbytes() failed -- out of memory");
    return ret;
}

void *getzbytes(size_t nbytes)
{
    return getbytes(nbytes);
}

void *copybytes(const void *src, size_t nbytes)
{
    void *ret = getbytes(nbytes);
    if (nbytes && ret)
        memcpy(ret, src, nbytes);
    return ret;
}

void *resizebytes(void *old, size_t oldsize, size_t newsize)
{
    void *ret;
    calls++;
    if (newsize < 1)
        newsize = 1;
    if (oldsize < 1)
        oldsize = 1;
    if (deferring)
    {
        /* A new block, the old one kept for whoever may still read it. */
        ret = malloc(newsize);
        if (ret)
        {
            if (old)
                memcpy(ret, old, oldsize < newsize ? oldsize : newsize);
            keep(old);
        }
    }
    else
        ret = realloc(old, newsize);
    if (newsize > oldsize && ret)
        memset(((char *)ret) + oldsize, 0, newsize - oldsize);
    if (!ret)
        post("pd: resizebytes() failed -- out of memory");
    /* While the pool grows a ticking instance may read the block as soon as Pd stores its
     * address: its contents first. */
    if (deferring)
        RPD_RELEASE();
    return ret;
}

void freebytes(void *fatso, size_t nbytes)
{
    (void)nbytes;
    calls++;
    if (deferring)
        keep(fatso);
    else
        free(fatso);
}
