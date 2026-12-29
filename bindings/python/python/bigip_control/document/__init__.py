# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""The documents of the engines that extend BIG-IP, as objects.

There is one module for each engine: :mod:`~bigip_control.document.as3`,
:mod:`~bigip_control.document.onboarding`, :mod:`~bigip_control.document.fast`,
:mod:`~bigip_control.document.declarative_api`, :mod:`~bigip_control.document.iapps`
and :mod:`~bigip_control.document.iapps_lx`. Its ``parse`` reads a document::

    declaration = as3.parse(text)
    for service in declaration.all(as3.ServiceHttps):
        for certificate in service.server_tls.certificates:
            print(certificate.certificate)

``parse`` does no I/O. What does not follow the types is in ``findings``.
"""

from bigip_control.document._documents import (
    DeviceLink, Document, DocumentNode, DocumentObject, DocumentUser, Finding, Objects,
    UnknownObject,
)

__all__ = [
    "DeviceLink",
    "Document",
    "DocumentNode",
    "DocumentObject",
    "DocumentUser",
    "Finding",
    "Objects",
    "UnknownObject",
]
