/* What Pd's networking code (s_net.c) needs of <netdb.h>, for the browser's build of libpd
 * (wasm32-wasi has sockets only in name: every lookup fails, so [netsend], [netreceive] and
 * the GUI's connection report that they can't connect). */
#ifndef RIPPLE_PD_NETDB_H
#define RIPPLE_PD_NETDB_H

#include <sys/socket.h>
#include <netinet/in.h>

struct addrinfo
{
    int ai_flags;
    int ai_family;
    int ai_socktype;
    int ai_protocol;
    socklen_t ai_addrlen;
    struct sockaddr *ai_addr;
    char *ai_canonname;
    struct addrinfo *ai_next;
};

#define AI_PASSIVE 0x01
#define AI_CANONNAME 0x02
#define AI_NUMERICHOST 0x04
#define AI_V4MAPPED 0x08
#define AI_ALL 0x10
#define AI_ADDRCONFIG 0x20
#define AI_NUMERICSERV 0x400
#define NI_MAXHOST 255
#define NI_MAXSERV 32
#define NI_NUMERICHOST 0x01
#define NI_NUMERICSERV 0x02
#define EAI_FAIL -4
#define EAI_SYSTEM -11

static inline int getaddrinfo(const char *node, const char *service,
    const struct addrinfo *hints, struct addrinfo **res)
{
    (void)node; (void)service; (void)hints;
    *res = 0;
    return EAI_FAIL;
}
static inline void freeaddrinfo(struct addrinfo *ai) { (void)ai; }
static inline const char *gai_strerror(int e) { (void)e; return "no network in the browser"; }
static inline int getnameinfo(const struct sockaddr *sa, socklen_t salen, char *host,
    socklen_t hostlen, char *serv, socklen_t servlen, int flags)
{
    (void)sa; (void)salen; (void)host; (void)hostlen; (void)serv; (void)servlen; (void)flags;
    return EAI_FAIL;
}

#endif
