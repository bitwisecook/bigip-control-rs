// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#ifndef TCL_LSP_BIGIP_BINDING_CACHE_H
#define TCL_LSP_BIGIP_BINDING_CACHE_H

#include "control.h"

#ifdef __cplusplus
extern "C" {
#endif

/**
 * @file
 * Caches and lists of drivers. A cache or a list is a driver, so they nest in any order: a cache in
 * front of a list, a list of caches, or a list in a list.
 *
 * Only bigip_device_load(), bigip_device_load_kept() and bigip_device_names() can use an answer that
 * a cache kept. A transaction, its readback, an adoption and a recovery read from the device. A write
 * of the adaptor empties the caches of all its devices. A cache does not see a change by another
 * program. Its data is in memory only, and has no secret value.
 */

/** How long a cache keeps an answer, and how much memory it can use. */
typedef struct {
    uint64_t max_age_ms; /**< Longest time, in milliseconds. */
    size_t max_bytes; /**< Approximate limit of the memory, or 0 for 64 MiB. */
} bigip_cache_options;

/**
 * Makes a driver with a cache in front of another driver, which stays yours. A cache never keeps the
 * answers of an archive.
 */
bigip_result bigip_driver_cached(const bigip_driver *driver, const bigip_cache_options *options,
                                 bigip_driver **cached, bigip_error **error);
/**
 * Makes one driver from the drivers of one device, in order, such as REST and then tmsh. The drivers
 * stay yours. A read uses the first driver that answers, and the next driver gives the fields that
 * the first does not give. A write goes through the first driver that can carry it. All drivers must
 * reach the same device.
 */
bigip_result bigip_driver_list(const bigip_driver *const *drivers, size_t count, bigip_driver **list,
                               bigip_error **error);
/**
 * Gives a REST, tmsh, tmctl or archive driver another name, for the source of a field, errors and the
 * journal. The default is `rest`, `tmsh`, `tmctl` or `archive`. Two drivers of a device cannot have
 * the same name. A recovery needs the name that the run had.
 */
bigip_result bigip_driver_set_name(bigip_driver *driver, const char *name, bigip_error **error);

/** Each age that the caches permit, for bigip_device_load_kept(). */
#define BIGIP_ANY_AGE UINT64_MAX

/**
 * Loads objects as bigip_device_load() does, with kept answers that are less than `max_age_ms` old.
 * With 0 the device answers, and the caches keep the new answer. BIGIP_ANY_AGE is the same as
 * bigip_device_load().
 */
bigip_result bigip_device_load_kept(const bigip_device *device, const bigip_load_options *options,
                                    uint64_t max_age_ms, bigip_view **view, bigip_error **error);
/**
 * The time of the oldest answer in a view, in milliseconds after the start of 1970 in UTC. Returns
 * false if the source does not tell it.
 */
bool bigip_view_read_at(const bigip_view *view, int64_t *unix_ms);

/** The keys of the objects of a kind. */
typedef struct bigip_keys bigip_keys;
/** Reads the key of each object of a kind, such as `ltm/pool`, without its settings. */
bigip_result bigip_device_names(const bigip_device *device, const char *kind, const bigip_call *call,
                                bigip_keys **keys, bigip_error **error);
size_t bigip_keys_count(const bigip_keys *keys);
/** A key, lent until you free the keys. */
const bigip_key *bigip_keys_at(const bigip_keys *keys, size_t index);
void bigip_keys_free(bigip_keys *keys);

/** What a cache holds now. */
typedef struct {
    size_t entries; /**< Answers that it keeps. */
    size_t bytes; /**< Their approximate size. */
    uint64_t hits; /**< Answers that it gave. */
    uint64_t misses; /**< Questions that it asked the device. */
    size_t writes; /**< Writes that run or are in doubt. If there is one, each read goes to the device. */
} bigip_cache_status;
/** The status of each cache in the driver of a device. */
typedef struct bigip_caches bigip_caches;
/** Gives the status of each cache, with an inner cache before the outer one. It asks no device. */
bigip_result bigip_device_caches(const bigip_device *device, bigip_caches **caches, bigip_error **error);
size_t bigip_caches_count(const bigip_caches *caches);
/** The status of a cache, lent until you free the statuses. */
const bigip_cache_status *bigip_caches_at(const bigip_caches *caches, size_t index);
void bigip_caches_free(bigip_caches *caches);
/** Empties each cache of the device, for example after a change in the Configuration utility. */
bigip_result bigip_device_clear_caches(const bigip_device *device, bigip_error **error);

#ifdef __cplusplus
}
#endif
#endif
