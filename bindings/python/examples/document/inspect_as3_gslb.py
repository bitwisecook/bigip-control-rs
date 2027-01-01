# SPDX-License-Identifier: MIT

"""Inspect a declared DNS answer path and its references without contacting a device."""

from bigip_control.document import DeviceLink, Document, as3

APPLICATION = "/edge/checkout"
DECLARATION = {
    "class": "ADC",
    "schemaVersion": "3.54.0",
    "edge": {
        "class": "Tenant",
        "checkout": {
            "class": "Application",
            "domain": {
                "class": "GSLB_Domain",
                "domainName": "checkout.example.net",
                "resourceRecordType": "A",
                "poolLbMode": "ratio",
                "pools": [{"use": "checkoutPool", "ratio": 3}],
                "failureRcodeResponse": True,
                "failureRcode": "servfail",
                "failureRcodeTtl": 90,
            },
            "checkoutPool": {
                "class": "GSLB_Pool",
                "resourceRecordType": "A",
                "lbModePreferred": "ratio",
                "ttl": 45,
                "maxAnswersReturned": 1,
                "members": [
                    {"server": {"use": "eastServer"}, "virtualServer": "checkout-vs", "ratio": 2},
                    {
                        "server": {"bigip": "/Common/spare-dns"},
                        "virtualServer": "/Common/checkout-spare",
                        "ratio": 1,
                    },
                ],
                "monitors": [{"use": "checkoutMonitor"}, {"bigip": "/Common/tcp"}],
            },
            "eastServer": {
                "class": "GSLB_Server",
                "serverType": "bigip",
                "dataCenter": {"use": "east"},
                "devices": [{"address": "192.0.2.15"}],
                "virtualServerDiscoveryMode": "disabled",
                "virtualServers": [{"name": "checkout-vs", "address": "192.0.2.80", "port": 443}],
            },
            "east": {"class": "GSLB_Data_Center", "location": "East"},
            "checkoutMonitor": {
                "class": "GSLB_Monitor",
                "monitorType": "tcp",
                "interval": 10,
                "timeout": 31,
                "probeTimeout": 4,
                "send": "PING",
                "receive": "PONG",
            },
        },
    },
}


def read_domain(document: Document) -> as3.GslbDomain:
    # Start at the DNS name. The client gets an error answer when no pool is available.
    domain = document.at(f"{APPLICATION}/domain")
    assert isinstance(domain, as3.GslbDomain)
    assert domain.domain_name == "checkout.example.net"
    assert domain.resource_record_type == as3.GslbDomainResourceRecordType.A
    assert domain.pool_lb_mode == as3.GslbDomainPoolLbMode.RATIO
    assert domain.failure_rcode_response and domain.failure_rcode == as3.GslbDomainFailureRcode.SERVFAIL
    assert domain.failure_rcode_ttl == 90
    print(f"Domain: {domain.domain_name} {domain.resource_record_type}; {domain.failure_rcode} TTL {domain.failure_rcode_ttl} s")
    return domain


def read_pool_choice(domain: as3.GslbDomain) -> as3.GslbPool:
    assert domain.pools is not None
    # Follow the reference to the pool. The pool is in the same declaration.
    (choice,) = domain.pools
    assert isinstance(choice, as3.GslbDomainPools) and choice.ratio == 3
    pool = choice.use
    assert isinstance(pool, as3.GslbPool)
    print(f"Pool choice: ratio {choice.ratio}; local path {pool.node.path}")
    return pool


def read_pool_policy(pool: as3.GslbPool) -> None:
    # The declaration sets the TTL itself. `has` tells this apart from a default.
    assert pool.node.has("ttl")
    assert pool.ttl == 45 and pool.lb_mode_preferred == as3.GslbPoolLbModePreferred.RATIO
    print(f"Pool policy: {pool.lb_mode_preferred}; answer TTL {pool.ttl} s")


def read_a_pool(pool: as3.GslbPool) -> tuple[as3.GslbPoolMemberA, as3.GslbPoolMemberA, as3.GslbMonitor]:
    assert isinstance(pool, as3.GslbPoolA) and pool.max_answers_returned == 1
    assert pool.members is not None and pool.monitors is not None
    local, spare = pool.members
    # One monitor is in the declaration. The other one is an object on the device, so it stays a
    # reference.
    monitor, external = pool.monitors
    assert isinstance(monitor, as3.GslbMonitor) and isinstance(external, DeviceLink)
    assert external.path == "/Common/tcp" and external.kinds == ("gtm/monitor/*",)
    print(f"A pool: {pool.max_answers_returned} answer; external monitor {external.path} ({external.kinds[0]})")
    return local, spare, monitor


def read_members(local: as3.GslbPoolMemberA, spare: as3.GslbPoolMemberA) -> as3.GslbServer:
    # The members show the same difference. One server is declared, and the other one is on the
    # device.
    server = local.server
    external = spare.server
    assert isinstance(server, as3.GslbServer) and isinstance(external, DeviceLink)
    assert external.path == "/Common/spare-dns" and external.kinds == ("gtm/server",)
    assert local.ratio == 2 and local.virtual_server == "checkout-vs"
    assert spare.ratio == 1 and spare.virtual_server == "/Common/checkout-spare"
    print(f"Members: {local.virtual_server} weight {local.ratio}; external server {external.path} weight {spare.ratio}")
    return server


def read_server(server: as3.GslbServer) -> tuple[as3.GslbDataCenter, as3.GslbServerDevice]:
    center = server.data_center
    # A server has a data centre and its devices.
    (device,) = server.devices
    assert isinstance(center, as3.GslbDataCenter) and isinstance(device, as3.GslbServerDevice)
    print(f"Server: {server.node.path}; data centre {center.node.path}")
    return center, device


def read_bigip_server(server: as3.GslbServer) -> as3.GslbVirtualServer:
    assert isinstance(server, as3.GslbServerBigip)
    assert server.server_type == as3.GslbServerServerType.BIGIP
    assert server.virtual_server_discovery_mode == as3.GslbServerVirtualServerDiscoveryMode.DISABLED
    assert server.virtual_servers is not None
    # The discovery is off, so the declaration must list each virtual server.
    (listener,) = server.virtual_servers
    print(f"BIG-IP server: discovery {server.virtual_server_discovery_mode}; listener {listener.name}")
    return listener


def read_site(center: as3.GslbDataCenter) -> None:
    # The declaration names no prober pool, so the property is `None`.
    assert center.location == "East" and center.prober_pool is None
    print(f"Data centre: {center.location}; prober pool unspecified")


def read_device(device: as3.GslbServerDevice) -> None:
    assert str(device.address) == "192.0.2.15" and device.address_translation is None
    print(f"Device: {device.address}; translation unspecified")


def read_listener(listener: as3.GslbVirtualServer) -> None:
    assert listener.name == "checkout-vs" and str(listener.address) == "192.0.2.80"
    assert listener.port == 443 and listener.address_translation is None
    assert not listener.node.has("addressTranslation")
    print(f"Listener: {listener.name} at {listener.address}:{listener.port}; translation unspecified")


def read_monitor(monitor: as3.GslbMonitor) -> None:
    assert (monitor.interval, monitor.probe_timeout, monitor.timeout) == (10, 4, 31)
    print(f"Monitor timing: {monitor.interval} s interval; {monitor.probe_timeout} s probe; {monitor.timeout} s timeout")


def read_tcp_monitor(monitor: as3.GslbMonitor) -> None:
    assert isinstance(monitor, as3.GslbMonitorTcp) and monitor.monitor_type == "tcp"
    assert monitor.send == "PING" and monitor.receive == "PONG"
    print(f"TCP monitor: send {monitor.send}; receive {monitor.receive}")


if __name__ == "__main__":
    # Read the declaration and check it against the schema. This connects to no device.
    document = as3.parse(DECLARATION, as3.Adc)
    assert not document.findings
    # Follow the path of a DNS answer: domain, pool, member, server and listener.
    domain = read_domain(document)
    pool = read_pool_choice(domain)
    read_pool_policy(pool)
    local, spare, monitor = read_a_pool(pool)
    server = read_members(local, spare)
    center, device = read_server(server)
    listener = read_bigip_server(server)
    assert listener.name == local.virtual_server
    read_site(center)
    read_device(device)
    read_listener(listener)
    read_monitor(monitor)
    read_tcp_monitor(monitor)
