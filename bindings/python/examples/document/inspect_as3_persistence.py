# SPDX-License-Identifier: MIT

"""Inspect declared cookie persistence and source-address fallback."""

from bigip_control.document import Document, as3

APPLICATION = "/edge/web"
DECLARATION = {
    "class": "ADC",
    "schemaVersion": "3.54.0",
    "edge": {
        "class": "Tenant",
        "web": {
            "class": "Application",
            "service": {
                "class": "Service_HTTP",
                "virtualAddresses": ["192.0.2.80"],
                "persistenceMethods": [{"use": "sessionCookie"}],
                "fallbackPersistenceMethod": {"use": "sourceAffinity"},
            },
            "sessionCookie": {
                "class": "Persist",
                "persistenceMethod": "cookie",
                "cookieMethod": "insert",
                "cookieName": "CHECKOUT_AFFINITY",
                "duration": 180,
                "ttl": 60,
                "secure": True,
                "httpOnly": True,
            },
            "sourceAffinity": {
                "class": "Persist",
                "persistenceMethod": "source-address",
                "addressMask": "255.255.255.0",
                "duration": 120,
            },
        },
    },
}


def read_methods(document: Document) -> tuple[as3.Persist, as3.Persist]:
    service = document.at(f"{APPLICATION}/service")
    assert isinstance(service, as3.ServiceHttp)
    # The service has a first method, and a second one for a client that does not use the first.
    (primary,) = service.persistence_methods
    fallback = service.fallback_persistence_method
    assert isinstance(primary, as3.Persist) and isinstance(fallback, as3.Persist)
    assert primary.persistence_method == as3.PersistPersistenceMethod.COOKIE
    assert fallback.persistence_method == as3.PersistPersistenceMethod.SOURCE_ADDRESS
    print(f"Declared persistence: {primary.persistence_method}; fallback {fallback.persistence_method}")
    return primary, fallback


def read_cookie_profile(cookie: as3.Persist) -> None:
    assert isinstance(cookie, as3.PersistCookie)
    # The device puts this cookie in the response.
    assert cookie.cookie_method == as3.PersistCookieCookieMethod.INSERT
    assert cookie.cookie_name == "CHECKOUT_AFFINITY" and cookie.duration == 180
    print(f"Cookie: {cookie.cookie_name}; method {cookie.cookie_method}; duration {cookie.duration} s")


def read_cookie_insert(profile: as3.Persist) -> None:
    assert isinstance(profile, as3.PersistCookieInsert)
    # "Secure" keeps the cookie on HTTPS, and "HttpOnly" hides it from scripts in the page.
    assert profile.ttl == 60 and profile.secure and profile.http_only
    print(f"Cookie insert: TTL {profile.ttl} s; Secure {profile.secure}; HttpOnly {profile.http_only}")


def read_source_address(source: as3.Persist) -> None:
    assert isinstance(source, as3.PersistSourceAddress)
    # The clients of one /24 network go to the same server.
    assert str(source.address_mask) == "255.255.255.0" and source.duration == 120
    print(f"Source-address: mask {source.address_mask}; duration {source.duration} s")


if __name__ == "__main__":
    # Read the declaration and check it against the schema. This connects to no device.
    document = as3.parse(DECLARATION, as3.Adc)
    assert not document.findings
    primary, fallback = read_methods(document)
    read_cookie_profile(primary)
    read_cookie_insert(primary)
    read_source_address(fallback)
