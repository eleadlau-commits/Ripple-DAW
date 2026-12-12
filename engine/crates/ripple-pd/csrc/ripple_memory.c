/* Pd's allocator (in place of Pd's m_memory.c, from which it is derived: BSD-3, Miller
 * Puckette), counting its calls per thread so the engine's real-time tests see any allocation
 * a patch makes on the audio thread (rpd_allocations). */
#include <stdlib.h>
#include <string.h>
#include "m_pd.h"
#include "ripple_pd.h"

#ifdef _MSC_VER
#define RPD_THREAD __declspec(thread)
#else
#define RPD_THREAD __thread
#endif

static RPD_THREAD size_t calls;

size_t rpd_allocations(void)
{
    return calls;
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
    ret = realloc(old, newsize);
    if (newsize > oldsize && ret)
        memset(((char *)ret) + oldsize, 0, newsize - oldsize);
    if (!ret)
        post("pd: resizebytes() failed -- out of memory");
    return ret;
}

void freebytes(void *fatso, size_t nbytes)
{
    (void)nbytes;
    calls++;
    free(fatso);
}
