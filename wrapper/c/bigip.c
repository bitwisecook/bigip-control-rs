// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#define _POSIX_C_SOURCE 200809L
#include "bigip.h"

#include <errno.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

extern char **environ;

static int run_process(const char *executable, FILE *input, FILE *output) {
    posix_spawn_file_actions_t actions;
    if (posix_spawn_file_actions_init(&actions) != 0) return -1;

    int status = posix_spawn_file_actions_adddup2(&actions, fileno(input), STDIN_FILENO);
    if (status == 0) {
        status = posix_spawn_file_actions_adddup2(&actions, fileno(output), STDOUT_FILENO);
    }
    pid_t child;
    char *arguments[] = {(char *)executable, "binding", NULL};
    if (status == 0) {
        status = posix_spawnp(&child, executable, &actions, NULL, arguments, environ);
    }
    posix_spawn_file_actions_destroy(&actions);
    if (status != 0) return -1;
    pid_t waited;
    do {
        waited = waitpid(child, &status, 0);
    } while (waited < 0 && errno == EINTR);
    return waited == child && WIFEXITED(status) && WEXITSTATUS(status) == 0 ? 0 : -1;
}

static bigip_status read_response(FILE *output, char **response) {
    if (fseek(output, 0, SEEK_END) != 0) return BIGIP_OUTPUT_ERROR;
    long end = ftell(output);
    if (end <= 0 || end > 64L * 1024 * 1024 || fseek(output, 0, SEEK_SET) != 0) {
        return BIGIP_OUTPUT_ERROR;
    }

    size_t bytes = (size_t)end;
    char *data = malloc(bytes + 1);
    if (data == NULL) return BIGIP_OUTPUT_ERROR;
    if (fread(data, 1, bytes, output) != bytes || memchr(data, '\0', bytes) != NULL) {
        free(data);
        return BIGIP_OUTPUT_ERROR;
    }
    data[bytes] = '\0';
    *response = data;
    return BIGIP_OK;
}

bigip_status bigip_invoke(const char *executable, const char *request, char **response) {
    if (response == NULL) return BIGIP_INVALID_ARGUMENT;
    *response = NULL;
    if (request == NULL) return BIGIP_INVALID_ARGUMENT;

    FILE *input = tmpfile();
    FILE *output = tmpfile();
    bigip_status status = BIGIP_PROCESS_ERROR;
    if (input != NULL && output != NULL &&
        fputs(request, input) >= 0 && fflush(input) == 0 && fseek(input, 0, SEEK_SET) == 0 &&
        run_process(executable == NULL ? "bigip-control-bridge" : executable, input, output) == 0) {
        status = read_response(output, response);
    }
    if (input != NULL) fclose(input);
    if (output != NULL) fclose(output);
    return status;
}

void bigip_free(char *response) { free(response); }
