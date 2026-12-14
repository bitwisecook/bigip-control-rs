# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

namespace eval ::bigip {
    namespace export invoke
}

proc ::bigip::invoke {request {executable bigip-control-bridge}} {
    return [exec -- $executable binding << $request]
}

package provide bigip::binding 1.0
