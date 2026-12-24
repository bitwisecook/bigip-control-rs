# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

# A durable run and its outcome.

# A durable run.
oo::class create ::bigip::adaptor::Run {
    superclass ::bigip::adaptor::Handle

    method id {} {return [my Native run_id]}
    # The status, from the journal: a dictionary with the id, the state, the attempts and, if
    # the run did not commit or is in doubt, or a revert did not find an entry, the cause.
    method status {} {return [my Native run_status]}
    # Continues the run until it has an outcome or is in doubt.
    method outcome {args} {
        return [my own ::bigip::adaptor::Outcome [my Native run_outcome [my Timeout $args]]]
    }
    # Asks the core to stop the run at the next safe point. Returns the status.
    method stop {} {return [my Native run_stop]}
}

# The outcome of a run.
oo::class create ::bigip::adaptor::Outcome {
    superclass ::bigip::adaptor::Handle
    variable runObject

    # True when the run committed. False when the device already had the values.
    method committed {} {return [my Native committed]}
    # The attempt that committed, or an empty string.
    method attempt {} {return [my Native attempt]}
    method run {} {
        if {![info exists runObject] || ![info object isa object $runObject]} {
            set runObject [my own ::bigip::adaptor::Run [my Native outcome_run]]
        }
        return $runObject
    }
    # Accepts the steps of the revert that have no inverse.
    method accept_irreversible {} {my Native outcome_accept_irreversible}
    # Refuses each step of the revert that has no inverse, also after an accept.
    method forbid_irreversible {} {my Native outcome_forbid_irreversible}
    # Accepts a revert that runs as ordered groups.
    method accept_ordered {} {my Native outcome_accept_ordered}
    # A new transaction that restores the values before the run. Returns its outcome.
    method revert {args} {
        return [my own ::bigip::adaptor::Outcome [my Native revert [my Timeout $args]]]
    }
}
