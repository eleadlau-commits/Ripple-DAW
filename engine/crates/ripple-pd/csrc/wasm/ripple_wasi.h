/* Included ahead of every file of the browser's build of libpd (wasm32-wasi: see
 * scripts/build-pd-wasm.sh). WASI has no sockets, users, signals or interval timers; Pd's code
 * for its GUI connection, [netsend] and [netreceive] and its scheduler's timer still compiles
 * against these stand-ins, each of which fails (so those objects report that they can't work).
 * A patch's sound and messages need none of them. */
#ifndef RIPPLE_WASI_H
#define RIPPLE_WASI_H

#include <stddef.h>
#include <sys/types.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <errno.h>

#ifndef SO_ERROR
#define SO_ERROR 4
#endif
#ifndef SO_BROADCAST
#define SO_BROADCAST 6
#endif
#ifndef SO_REUSEADDR
#define SO_REUSEADDR 2
#endif
#ifndef SO_REUSEPORT
#define SO_REUSEPORT 15
#endif
#ifndef SO_RCVBUF
#define SO_RCVBUF 8
#endif
#ifndef SO_SNDBUF
#define SO_SNDBUF 7
#endif
#ifndef SO_KEEPALIVE
#define SO_KEEPALIVE 9
#endif
#ifndef SOL_SOCKET
#define SOL_SOCKET 1
#endif
#ifndef IPPROTO_IP
#define IPPROTO_IP 0
#endif
#ifndef EAI_BADFLAGS
#define EAI_BADFLAGS -1
#define EAI_NONAME -2
#define EAI_AGAIN -3
#define EAI_FAMILY -6
#define EAI_SOCKTYPE -7
#define EAI_SERVICE -8
#define EAI_MEMORY -10
#endif

static inline int ripple_no_socket(void) { errno = ENOSYS; return -1; }
#define socket(a, b, c) ripple_no_socket()
#define connect(s, a, l) ripple_no_socket()
#define bind(s, a, l) ripple_no_socket()
#define listen(s, n) ripple_no_socket()
#define accept(s, a, l) ripple_no_socket()
#define recvfrom(s, b, n, f, a, l) ripple_no_socket()
#define sendto(s, b, n, f, a, l) ripple_no_socket()
#define getsockname(s, a, l) ripple_no_socket()
#define getpeername(s, a, l) ripple_no_socket()
#define setsockopt(s, l, o, v, n) ripple_no_socket()
#define getsockopt(s, l, o, v, n) ripple_no_socket()

/* This wasi-libc gives sockets and pipes one type (0xc000), which [file stat] can't tell
 * apart: pipes get POSIX's own number again. */
#include <sys/stat.h>
#undef S_IFIFO
#define S_IFIFO 0010000

/* Signals: only their names (with _WASI_EMULATED_SIGNAL), never sent. */
#include <signal.h>
struct sigaction
{
    void (*sa_handler)(int);
    sigset_t sa_mask;
    int sa_flags;
};
static inline int sigaction(int s, const struct sigaction *a, struct sigaction *o)
{
    (void)s; (void)a; (void)o;
    return 0;
}
struct itimerval
{
    struct timeval it_interval;
    struct timeval it_value;
};
#define ITIMER_REAL 0
static inline int setitimer(int w, const struct itimerval *v, struct itimerval *o)
{
    (void)w; (void)v; (void)o;
    return 0;
}

/* Processes: Pd starts its GUI with these; there is none to start. */
static inline int fork(void) { errno = ENOSYS; return -1; }
static inline int pipe(int fd[2]) { (void)fd; errno = ENOSYS; return -1; }
static inline int dup2(int a, int b) { (void)a; (void)b; errno = ENOSYS; return -1; }
#define execl(...) (errno = ENOSYS, -1)

static inline int getuid(void) { return 0; }
static inline int geteuid(void) { return 0; }
static inline int setuid(int u) { (void)u; return 0; }

#endif
