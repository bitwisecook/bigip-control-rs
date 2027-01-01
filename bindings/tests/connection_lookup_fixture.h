// SPDX-License-Identifier: MIT

#ifndef BIGIP_TEST_CONNECTION_LOOKUP_FIXTURE_H
#define BIGIP_TEST_CONNECTION_LOOKUP_FIXTURE_H

#define CONNECTION_LOOKUP_TARGET "/mgmt/tm/sys/connection?options=cs-client-addr,2001:db8::80%257,cs-client-port,4321,ss-server-port,8443,all-properties"
#define CONNECTION_LOOKUP_REPLY(origin_port) \
    "{\"kind\":\"tm:sys:connection:connectionstats\",\"selfLink\":\"https://localhost" \
    CONNECTION_LOOKUP_TARGET "&ver=21.1.0.1\",\"entries\":{\"row\":{\"nestedStats\":{\"entries\":{" \
    "\"csClientAddr\":{\"description\":\"2001:db8::80%7\"},\"csClientPort\":{\"value\":4321}," \
    "\"csServerAddr\":{\"description\":\"192.0.2.9\"},\"csServerPort\":{\"value\":443}," \
    "\"ssClientAddr\":{\"description\":\"192.0.2.10\"},\"ssClientPort\":{\"value\":3210}," \
    "\"ssServerAddr\":{\"description\":\"198.51.100.10\"},\"ssServerPort\":{\"value\":" origin_port "}," \
    "\"csBytesIn\":{\"value\":9007199254740993},\"protocol\":{\"value\":6}}}}}}"

#endif
