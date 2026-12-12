/* The few POSIX threads calls Pd uses, on Windows' own primitives, for building libpd with
 * MSVC without a pthreads library (crates/ripple-pd/build.rs puts this folder on the include
 * path for MSVC only). Mutexes and read-write locks are SRW locks (Pd never locks one
 * recursively), condition variables are CONDITION_VARIABLEs, threads are _beginthreadex. */
#ifndef RIPPLE_PD_PTHREAD_H
#define RIPPLE_PD_PTHREAD_H

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#include <process.h>
#include <errno.h>
#include <stdlib.h>
#include <time.h>
#include <sys/timeb.h>

#ifndef ETIMEDOUT
#define ETIMEDOUT 138
#endif

typedef SRWLOCK pthread_mutex_t;
typedef SRWLOCK pthread_rwlock_t;
typedef CONDITION_VARIABLE pthread_cond_t;
typedef void *pthread_mutexattr_t;
typedef void *pthread_condattr_t;
typedef void *pthread_attr_t;

#define PTHREAD_MUTEX_INITIALIZER SRWLOCK_INIT
#define PTHREAD_RWLOCK_INITIALIZER SRWLOCK_INIT

typedef struct ripple_pthread *ripple_pthread_p;
struct ripple_pthread
{
    HANDLE handle;
    DWORD id;
    void *(*fn)(void *);
    void *arg;
    void *result;
};
/* A thread: its id, and (for one this made) what pthread_join needs. */
typedef struct
{
    DWORD id;
    ripple_pthread_p made;
} pthread_t;

static __inline int pthread_mutex_init(pthread_mutex_t *m, const pthread_mutexattr_t *a)
{
    (void)a;
    InitializeSRWLock(m);
    return 0;
}
static __inline int pthread_mutex_destroy(pthread_mutex_t *m) { (void)m; return 0; }
static __inline int pthread_mutex_lock(pthread_mutex_t *m) { AcquireSRWLockExclusive(m); return 0; }
static __inline int pthread_mutex_unlock(pthread_mutex_t *m) { ReleaseSRWLockExclusive(m); return 0; }
static __inline int pthread_mutex_trylock(pthread_mutex_t *m)
{
    return TryAcquireSRWLockExclusive(m) ? 0 : EBUSY;
}

/* SRW locks don't say which way they are held, and Pd lets go of either with
 * pthread_rwlock_unlock, so each thread counts the write locks it holds (only s_inter.c's one
 * read-write lock uses these, so a count per file is enough). */
static __declspec(thread) int ripple_rw_writing;
static __inline int pthread_rwlock_rdlock(pthread_rwlock_t *l) { AcquireSRWLockShared(l); return 0; }
static __inline int pthread_rwlock_tryrdlock(pthread_rwlock_t *l)
{
    return TryAcquireSRWLockShared(l) ? 0 : EBUSY;
}
static __inline int pthread_rwlock_wrlock(pthread_rwlock_t *l)
{
    AcquireSRWLockExclusive(l);
    ripple_rw_writing++;
    return 0;
}
static __inline int pthread_rwlock_unlock(pthread_rwlock_t *l)
{
    if (ripple_rw_writing > 0)
    {
        ripple_rw_writing--;
        ReleaseSRWLockExclusive(l);
    }
    else
        ReleaseSRWLockShared(l);
    return 0;
}

static __inline int pthread_cond_init(pthread_cond_t *c, const pthread_condattr_t *a)
{
    (void)a;
    InitializeConditionVariable(c);
    return 0;
}
static __inline int pthread_cond_destroy(pthread_cond_t *c) { (void)c; return 0; }
static __inline int pthread_cond_signal(pthread_cond_t *c) { WakeConditionVariable(c); return 0; }
static __inline int pthread_cond_broadcast(pthread_cond_t *c) { WakeAllConditionVariable(c); return 0; }
static __inline int pthread_cond_wait(pthread_cond_t *c, pthread_mutex_t *m)
{
    SleepConditionVariableSRW(c, m, INFINITE, 0);
    return 0;
}
static __inline int pthread_cond_timedwait(pthread_cond_t *c, pthread_mutex_t *m,
    const struct timespec *at)
{
    struct __timeb64 now;
    __int64 ms;
    _ftime64(&now);
    ms = ((__int64)at->tv_sec - now.time) * 1000 + at->tv_nsec / 1000000 - now.millitm;
    if (ms < 0)
        ms = 0;
    if (!SleepConditionVariableSRW(c, m, (DWORD)ms, 0))
        return GetLastError() == ERROR_TIMEOUT ? ETIMEDOUT : EINVAL;
    return 0;
}

static unsigned __stdcall ripple_pthread_main(void *p)
{
    ripple_pthread_p t = (ripple_pthread_p)p;
    t->result = t->fn(t->arg);
    return 0;
}
static __inline int pthread_create(pthread_t *t, const pthread_attr_t *a, void *(*fn)(void *),
    void *arg)
{
    ripple_pthread_p made = (ripple_pthread_p)calloc(1, sizeof(*made));
    unsigned id = 0;
    (void)a;
    if (!made)
        return EAGAIN;
    made->fn = fn;
    made->arg = arg;
    made->handle = (HANDLE)_beginthreadex(0, 0, ripple_pthread_main, made, 0, &id);
    if (!made->handle)
    {
        free(made);
        return EAGAIN;
    }
    made->id = id;
    t->id = id;
    t->made = made;
    return 0;
}
static __inline int pthread_join(pthread_t t, void **result)
{
    if (!t.made)
        return EINVAL;
    WaitForSingleObject(t.made->handle, INFINITE);
    CloseHandle(t.made->handle);
    if (result)
        *result = t.made->result;
    free(t.made);
    return 0;
}
static __inline pthread_t pthread_self(void)
{
    pthread_t t;
    t.id = GetCurrentThreadId();
    t.made = 0;
    return t;
}
static __inline int pthread_equal(pthread_t a, pthread_t b) { return a.id == b.id; }

struct sched_param
{
    int sched_priority;
};
#define SCHED_OTHER 0
#define SCHED_FIFO 1
#define SCHED_RR 2
static __inline int pthread_setschedparam(pthread_t t, int policy, const struct sched_param *p)
{
    (void)t;
    (void)policy;
    (void)p;
    return 0;
}

#endif
