# SPDX-License-Identifier: MIT

import sys
from f5orchestrator import adaptor, drivers

snapshot = adaptor.Adaptor(driver=drivers.SCF(sys.argv[1]))
virtual = adaptor.ObjectId(
    authority="east",
    partition="Common",
    kind=adaptor.ObjectKind.VIRTUAL,
    name="/Common/checkout",
)
view = snapshot.observe(virtual, fields=("destination", "pool"))
if view.state is adaptor.ObservationState.PRESENT and view.destination:
    print(view.destination.address, view.destination.route_domain, view.destination.port)
