// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#define _POSIX_C_SOURCE 200809L
#include "bigip.h"

#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <unistd.h>

extern char **environ;

enum { RESPONSE_LIMIT = 64 * 1024 * 1024 };

#ifdef MSG_NOSIGNAL
#define SEND_FLAGS MSG_NOSIGNAL
#else
#define SEND_FLAGS 0
#endif

static void close_all(int *descriptors, size_t count) {
    for (size_t index = 0; index < count; index++) {
        if (descriptors[index] >= 0) close(descriptors[index]);
        descriptors[index] = -1;
    }
}

static int set_flags(int descriptor) {
    int flags = fcntl(descriptor, F_GETFD);
    if (flags < 0 || fcntl(descriptor, F_SETFD, flags | FD_CLOEXEC) != 0) return -1;
    flags = fcntl(descriptor, F_GETFL);
    return flags < 0 ? -1 : fcntl(descriptor, F_SETFL, flags | O_NONBLOCK);
}

static int spawn(const char *executable, int input, int output, pid_t *child) {
    posix_spawn_file_actions_t actions;
    if (posix_spawn_file_actions_init(&actions) != 0) return -1;
    int status = posix_spawn_file_actions_adddup2(&actions, input, STDIN_FILENO);
    if (status == 0) status = posix_spawn_file_actions_adddup2(&actions, output, STDOUT_FILENO);
    char *arguments[] = {(char *)executable, "binding", NULL};
    if (status == 0) status = posix_spawnp(child, executable, &actions, NULL, arguments, environ);
    posix_spawn_file_actions_destroy(&actions);
    return status == 0 ? 0 : -1;
}

// Sends the request through a socket and reads the response from a pipe at the same time, so
// neither side waits for the other. The request, which can hold a password, is never in a file.
// A write to a socket whose reader stopped gives EPIPE, not SIGPIPE.
static bigip_status exchange(int input, int output, const char *request, char **response) {
    size_t length = strlen(request), sent = 0, used = 0, capacity = 0;
    char *data = NULL;
    bigip_status status = BIGIP_OK;
    if (length == 0) {
        shutdown(input, SHUT_WR);
        sent = length;
    }
    while (status == BIGIP_OK) {
        struct pollfd ready[2] = {{.fd = output, .events = POLLIN}, {.fd = input, .events = POLLOUT}};
        nfds_t count = sent < length ? 2 : 1;
        if (poll(ready, count, -1) < 0) {
            if (errno == EINTR) continue;
            status = BIGIP_PROCESS_ERROR;
            break;
        }
        if (count == 2 && (ready[1].revents & (POLLOUT | POLLERR | POLLHUP)) != 0) {
            ssize_t written = send(input, request + sent, length - sent, SEND_FLAGS);
            if (written > 0) {
                sent += (size_t)written;
                if (sent == length) shutdown(input, SHUT_WR);
            } else if (written < 0 && errno != EAGAIN && errno != EWOULDBLOCK && errno != EINTR) {
                status = BIGIP_PROCESS_ERROR;
            }
        }
        if ((ready[0].revents & (POLLIN | POLLERR | POLLHUP)) != 0) {
            if (used == capacity) {
                size_t next = capacity == 0 ? 64 * 1024 : capacity * 2;
                if (next > RESPONSE_LIMIT + 1) next = RESPONSE_LIMIT + 1;
                char *grown = next > capacity ? realloc(data, next) : NULL;
                if (grown == NULL) {
                    status = BIGIP_OUTPUT_ERROR;
                    break;
                }
                data = grown;
                capacity = next;
            }
            ssize_t read_bytes = read(output, data + used, capacity - used);
            if (read_bytes > 0) {
                used += (size_t)read_bytes;
                if (used > RESPONSE_LIMIT) status = BIGIP_OUTPUT_ERROR;
            } else if (read_bytes == 0) {
                break;
            } else if (errno != EAGAIN && errno != EWOULDBLOCK && errno != EINTR) {
                status = BIGIP_OUTPUT_ERROR;
            }
        }
    }
    if (status == BIGIP_OK && (sent != length || used == 0 || memchr(data, '\0', used) != NULL)) {
        status = sent != length ? BIGIP_PROCESS_ERROR : BIGIP_OUTPUT_ERROR;
    }
    if (status == BIGIP_OK) {
        char *text = realloc(data, used + 1);
        if (text == NULL) {
            status = BIGIP_OUTPUT_ERROR;
        } else {
            data = text;
            data[used] = '\0';
            *response = data;
            return BIGIP_OK;
        }
    }
    free(data);
    return status;
}

bigip_status bigip_invoke(const char *executable, const char *request, char **response) {
    if (response == NULL) return BIGIP_INVALID_ARGUMENT;
    *response = NULL;
    if (request == NULL) return BIGIP_INVALID_ARGUMENT;

    int input[2] = {-1, -1}, output[2] = {-1, -1};
    if (socketpair(AF_UNIX, SOCK_STREAM, 0, input) != 0) return BIGIP_PROCESS_ERROR;
    if (pipe(output) != 0) {
        close_all(input, 2);
        return BIGIP_PROCESS_ERROR;
    }
#ifdef SO_NOSIGPIPE
    int one = 1;
    setsockopt(input[0], SOL_SOCKET, SO_NOSIGPIPE, &one, sizeof one);
#endif
    int ends[4] = {input[0], input[1], output[0], output[1]};
    for (size_t index = 0; index < 4; index++) {
        int flags = fcntl(ends[index], F_GETFD);
        if (flags < 0 || fcntl(ends[index], F_SETFD, flags | FD_CLOEXEC) != 0) {
            close_all(ends, 4);
            return BIGIP_PROCESS_ERROR;
        }
    }
    pid_t child;
    if (spawn(executable == NULL ? "bigip-control-bridge" : executable, input[1], output[1], &child) != 0) {
        close_all(ends, 4);
        return BIGIP_PROCESS_ERROR;
    }
    close(input[1]);
    close(output[1]);
    int parent[2] = {input[0], output[0]};
    bigip_status status = set_flags(input[0]) == 0 && set_flags(output[0]) == 0
                              ? exchange(input[0], output[0], request, response)
                              : BIGIP_PROCESS_ERROR;
    close_all(parent, 2);
    int exit_status = 0;
    pid_t waited;
    do {
        waited = waitpid(child, &exit_status, 0);
    } while (waited < 0 && errno == EINTR);
    if (waited != child || !WIFEXITED(exit_status) || WEXITSTATUS(exit_status) != 0) {
        free(*response);
        *response = NULL;
        return BIGIP_PROCESS_ERROR;
    }
    return status;
}

void bigip_free(char *response) { free(response); }
