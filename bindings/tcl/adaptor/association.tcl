# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

oo::class create ::bigip::adaptor::ConnectedEstate {
    superclass ::bigip::adaptor::Handle

    # The resolver prefix receives the exact selector and returns an ordered list of source dictionaries.
    method workload_associations {lookup resolver args} {
        return [my Native workload_associations $lookup $resolver [my Timeout $args]]
    }
}
