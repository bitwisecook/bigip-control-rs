# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# Decodes one provisioned audit or LTM stream in the current interpreter.
oo::class create ::bigip::adaptor::LogReader {
    superclass ::bigip::adaptor::Handle

    # Start at a fresh record boundary for the verified member.
    constructor {source authority member version build} {
        package require bigip::native 1.0
        next [::bigip::_adaptor log_open $source $authority $member $version $build]
    }

    # Supply ordered bytes and a host receipt time in Unix milliseconds.
    method push {bytes receivedAtMs} {
        return [my Native log_push $bytes $receivedAtMs]
    }

    # Discard a partial record and return a gap. Resume at a fresh record boundary.
    method interrupted {receivedAtMs} {
        return [my Native log_interrupted $receivedAtMs]
    }
}
