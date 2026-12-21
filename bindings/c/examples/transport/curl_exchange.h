// SPDX-License-Identifier: MIT

#ifndef BIGIP_EXAMPLE_CURL_EXCHANGE_H
#define BIGIP_EXAMPLE_CURL_EXCHANGE_H

#include <curl/curl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

// The options of one device. Each request has its own connection.
typedef struct {
    const char *host;
    const char *username;
    const char *password;
    long port;
    const char *ca_file;
} device;

static size_t add_body(char *data, size_t size, size_t count, void *answer) {
    return bigip_rest_answer_add_body(answer, data, size * count) ? size * count : 0;
}

static bool send_request(CURL *curl, const device *device, const bigip_rest_message *request,
                         struct curl_slist **headers, bigip_rest_answer *answer) {
    char url[8192], header[8192];
    int size = snprintf(url, sizeof url, "https://%s:%ld%s", device->host, device->port, request->target);
    if (size < 0 || (size_t)size >= sizeof url) return false;
    for (size_t i = 0; i < request->header_count; ++i) {
        const bigip_rest_header *item = &request->headers[i];
        size = snprintf(header, sizeof header, "%.*s: %.*s", (int)item->name.length, (const char *)item->name.data,
                        (int)item->value.length, (const char *)item->value.data);
        if (size < 0 || (size_t)size >= sizeof header) return false;
        struct curl_slist *longer = curl_slist_append(*headers, header);
        if (!longer) return false;
        *headers = longer;
    }
    curl_easy_setopt(curl, CURLOPT_URL, url);
    curl_easy_setopt(curl, CURLOPT_CUSTOMREQUEST, request->method);
    curl_easy_setopt(curl, CURLOPT_HTTPHEADER, *headers);
    curl_easy_setopt(curl, CURLOPT_USERAGENT, "shop-release/1");
    curl_easy_setopt(curl, CURLOPT_USERNAME, device->username);
    curl_easy_setopt(curl, CURLOPT_PASSWORD, device->password);
    curl_easy_setopt(curl, CURLOPT_TIMEOUT, 30L);
    if (device->ca_file) curl_easy_setopt(curl, CURLOPT_CAINFO, device->ca_file);
    curl_easy_setopt(curl, CURLOPT_WRITEFUNCTION, add_body);
    curl_easy_setopt(curl, CURLOPT_WRITEDATA, answer);
    if (request->body.length) {
        // libcurl reads the body from this memory, and makes no copy of it.
        curl_easy_setopt(curl, CURLOPT_POSTFIELDSIZE_LARGE, (curl_off_t)request->body.length);
        curl_easy_setopt(curl, CURLOPT_POSTFIELDS, request->body.data);
    }
    if (curl_easy_perform(curl) != CURLE_OK) return false;

    long status = 0;
    curl_easy_getinfo(curl, CURLINFO_RESPONSE_CODE, &status);
    struct curl_header *item = NULL;
    while ((item = curl_easy_nextheader(curl, CURLH_HEADER, -1, item)) != NULL) {
        if (!bigip_rest_answer_add_header(answer, item->name, item->value)) return false;
    }
    return bigip_rest_answer_set_status(answer, (uint16_t)status);
}

static bool curl_driver(void *context, const bigip_rest_message *request, bigip_rest_answer *answer) {
    CURL *curl = curl_easy_init();
    struct curl_slist *headers = NULL;
    bool sent = curl && send_request(curl, context, request, &headers, answer);
    curl_slist_free_all(headers);
    curl_easy_cleanup(curl);
    return sent;
}

#endif
