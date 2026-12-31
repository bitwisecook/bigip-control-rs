# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

package require doctools

proc render {source target text} {
    set renderer [::doctools::new %AUTO% -format html -file $source]
    try {
        set html [$renderer format $text]
        set output [open $target w]
        try {
            fconfigure $output -encoding utf-8
            puts $output $html
        } finally {
            close $output
        }
    } finally {
        $renderer destroy
    }
}

proc arguments {class method} {
    if {![catch {info class definition $class $method} definition]} {
        return [lindex $definition 0]
    }
    foreach base [info class superclasses $class] {
        if {$method in [info class methods $base -all]} {
            return [arguments $base $method]
        }
    }
    return {}
}

proc signature {arguments} {
    set signature {}
    foreach argument $arguments {
        if {[llength $argument] == 2} {
            append signature " " [format {[opt [arg %s]]} [lindex $argument 0]]
        } else {
            append signature " " [format {[arg %s]} $argument]
        }
    }
    return $signature
}

lassign $argv source destination
set input [open $source r]
try {
    set content [read $input]
} finally {
    close $input
}
set examples [file join [file dirname $source] examples]
set substitutions {}
foreach {marker script} [regexp -all -inline {\[comment \{example ([a-z0-9_]+/[a-z0-9_]+\.tcl)\}\]} $content] {
    set input [open [file join $examples $script] r]
    try {
        lappend substitutions $marker [format {[example {%s}]} [read $input]]
    } finally {
        close $input
    }
}
set content [string map $substitutions $content]
source [file join [file dirname $source] bigip.tcl]

set reference {[section {Class reference}]
[list_begin itemized]
}
# `::bigip::Adaptor open` gives the objects of the namespace adaptor.
set classes [concat [info commands ::bigip::*] [info commands ::bigip::adaptor::*]]
foreach class [lsort -command {apply {{a b} {string compare [namespace tail $a] [namespace tail $b]}}} $classes] {
    if {![info object isa class $class]} {continue}
    set name [namespace tail $class]
    if {$name in {Owned Layer Handle DriverHandle}} {continue}
    set class_command [string map {::adaptor:: ::} $class]
    append reference [format {[item] [uri %s.html %s]} $name $name] \n
    set page [format {[manpage_begin %s n 2.0]
[moddesc {BIG-IP TclOO reference}]
[titledesc {%s}]
[description]
[uri index.html {TclOO manual and examples}]
} $name $class]
    switch -- $name {
        LogReader {
            append page {[para]
Start at a fresh record boundary on the verified member. Pass ordered
binary chunks to [method push]. A rejected chunk consumes no bytes.
[para]
A batch carries the verified origin, host receipt time and structured
evidence. The returned dictionary is independent of the reader. Use
[method interrupted] after losing continuity and reconcile the affected
source. Use [method destroy] to release the native reader.
}
        }
        Device {
            append page {[para]
Select an authority with [uri Adaptor.html#device {adaptor device}]. The lookup does no I/O.
Use [uri #load {device load}] to read the selected source. It waits on the Tcl command
and returns a [uri View.html {view}] without changing configuration. Use [option -timeout]
for the wait limit in milliseconds. Zero gives no limit. A timeout is a Tcl error with
[option -errorcode] beginning [const {BIGIP CANCELLED bigip.wait.timeout}].
Use [uri #load_kept {device load_kept}] with an explicit positive age to permit an
earlier observation from a [uri CachedDriver.html {cached driver}].
[para]
The device owns each view and the view owns its object commands. Keep the view and its
owners alive while you use those commands. Use [method destroy] to release the view and
its objects when you finish.
[para]
A view holds evidence from one load. Its lookups do no I/O. [uri View.html#find {view find}]
returns an empty string for confirmed absence. An unread object gives
[const {BIGIP INVALID bigip.view.not-loaded}]. Use [uri View.html#to_dict {view to_dict}]
to inspect the source, presence and field states. If you request [option -partial] 1,
[uri View.html#refused {view refused}] gives the error for each kind that the source refused.
[para]
[uri ../python-api/glossary.html#term-View {View}] ·
[uri ../python-api/glossary.html#term-Observation {Observation}].
}
        }
        BashDriver {
            append page {[para]
Inspects an authenticated Bash login on native SSH. Construction does no I/O.
[uri #capabilities {capabilities}] verifies the login and returns [const version],
[const protected_input] and [const protected_replies]. This read can contact the
device. Supply the SSH credentials provider with [option -providers] and bound
the wait in milliseconds with [option -timeout].
[para]
To load or change device configuration, use [uri Connection.html#tmsh_over_bash {Connection tmsh_over_bash}]
with a [uri TmshDriver.html {TmshDriver}]. This requires an authenticated Bash login.
[para]
[uri ../bindings/tcl/docs/reference/adaptor/ssh.html#select-tmsh-over-bash {Tcl Bash route guide}] ·
[uri ../bindings/tcl/examples/adaptor/bash_route.tcl {Complete offline setup}].
}
        }
        RoutedDriver {
            append page {[para]
Retains a bare [uri RestDriver.html {REST}] or [uri TmshDriver.html {tmsh}] primary and
at least one named route. Use the same connection bindings for the primary and its
routes. REST takes the TMUI route. tmsh can also take ASM over shell and a ZoneRunner
shell. Construction does no I/O. Register the driver with [uri Adaptor.html#open {adaptor open}].
[para]
[uri ../bindings/tcl/docs/reference/adaptor/adaptor.html#compose-a-primary-driver-with-operation-routes {Route and carrier rules}] ·
[uri ../bindings/tcl/examples/adaptor/routed_driver.tcl {Runnable example}] ·
[uri ../docs/design/api/adaptor.html#driver-composition-diagram {Linked driver composition diagram}].
}
        }
        ListDriver {
            append page {[para]
Retains an ordered list of drivers for one authority. A read falls back only
after the previous driver did not send. The first driver that can carry the
whole change writes it. Give the resulting driver to [uri Adaptor.html#open {adaptor open}].
[para]
[uri ../docs/design/api/adaptor.html#driver-composition-diagram {Linked driver composition diagram}].
}
        }
        CachedDriver {
            append page {[para]
Retains a driver and limits the age and approximate size of kept observations.
Use [uri Device.html#load_kept {device load_kept}] to permit an earlier observation.
Ordinary loads, transaction baselines, qualification, readback and recovery use fresh evidence.
[para]
[uri ../docs/design/api/adaptor.html#caches {Shared cache rules}].
}
        }
        Run {
            append page {[para]
Use [uri #status {status}] to read the recorded state. Use [uri #outcome {outcome}]
to get the result or continue the same attempt. This synchronous call can contact
the device. [uri #stop {Stop}] requests a safe stop. Use the outcome to check the
effect of a change that reached the device.
[para]
A transaction owns the run it returns. The adaptor owns a run reopened through
[uri Adaptor.html#run {adaptor run}]. Save the ID from [uri #id {id}] as a string.
With a durable [uri ../python-api/glossary.html#term-Journal {journal}], reopen
that ID after a process restart. The run owns the outcome it returns.
[para]
[uri ../bindings/tcl/examples/adaptor/continue_after_timeout.tcl {Run the timeout fixture}] ·
[uri ../docs/design/async-calls.html#recovering-an-admitted-run {Same-run recovery}] ·
[uri ../docs/design/execution-timelines.html#checked-execution-sequence {Shared execution sequence}].
}
        }
        Transaction {
            append page {[para]
Create a draft with [uri Device.html#transaction {device transaction}]. Edits change the draft.
Use [uri #load {load}] to read the baseline and [uri #preview {preview}] to inspect a Tcl
dictionary with [const ready], [const changes] and [const blockers]. Preview sends no request
and admits no run. An unread baseline can give [const ready] 0 with no blockers. The
[const json] entry then describes the objects that the load needs to read.
[para]
[uri #qualify {qualify}] can read fresh evidence before it accepts the proposal. It sends no
configuration write and admits no run. [uri #submit {Submit}] qualifies and admits the change,
then returns a [uri Run.html {run}] before waiting for its outcome. [uri #commit {Commit}]
qualifies and admits the change, then waits for its outcome.
[para]
If [uri #commit {commit}] gives [const {BIGIP CANCELLED bigip.wait.timeout}],
read the [const run] field from its error. If the field is absent, keep the
transaction and check [uri #run {transaction run}] while admission settles.
Use [uri Adaptor.html#run {adaptor run}] with the saved ID to open that run.
[uri Run.html#status {Run status}] reads the journal. [uri Run.html#outcome {Run outcome}]
can continue the same attempt. Each wait has its own [option -timeout].
[para]
The [uri ../bindings/tcl/examples/adaptor/continue_after_timeout.tcl {complete Tcl fixture}]
holds the first write, catches the timeout and recovers the original run.
The [uri ../bindings/tcl/docs/errors.html#continue-after-a-tcl-timeout {timeout guide}]
shows both run lookup paths.
[para]
The device owns the transaction. The transaction owns the run and outcome commands it
returns. Keep their owners alive while you use the commands. The preview dictionary
stays available after the transaction is destroyed.
[para]
[uri ../docs/design/execution-timelines.html#preview-and-qualification {Preview and qualification}] ·
[uri ../bindings/tcl/docs/errors.html#tcl-execution-flow {Shared execution and recovery diagram}] ·
[uri ../python-api/glossary.html#term-Admission {Admission}].
}
        }
    }
    append page {[section Methods]
[list_begin definitions]
}
    switch -- $name {
        LogReader {
            append page {[call [cmd ::bigip::adaptor::LogReader] [method new] [arg source] [arg authority] [arg member] [arg version] [arg build]]
}
        }
        BashDriver {
            append page {[call [cmd ::bigip::BashDriver] [method new] [arg ssh]]
}
        }
        RoutedDriver {
            append page {[call [cmd ::bigip::RoutedDriver] [method new] [arg primary] [opt {-tmui driver}] [opt {-asm-shell connection}] [opt {-zonerunner-shell connection}]]
}
        }
        ListDriver {
            append page {[call [cmd ::bigip::ListDriver] [method new] [arg drivers] [opt {-rule ordered}]]
}
        }
        CachedDriver {
            append page {[call [cmd ::bigip::CachedDriver] [method new] [arg driver] [arg maxAgeMs] [opt {-max-bytes bytes}]]
}
        }
    }
    set methods [lsort [info class methods $class -all]]
    if {$name eq "Device"} {
        # Keep the existing numeric doctools method anchors on their original calls.
        foreach added {load_kept download_encrypted_ucs} {
            if {$added in $methods} {
                set methods [lsearch -all -inline -not -exact $methods $added]
                lappend methods $added
            }
        }
    }
    foreach method $methods {
        if {$method eq "destroy"} {continue}
        set synopsis [format {[method %s]%s} $method [signature [arguments $class $method]]]
        append page [format {[call %s]} $synopsis] \n
        if {$name eq "RestDriver" && $method eq "lookup_connections"} {
            append page {Reads one bounded connection table matching every endpoint selector.
Returns a [uri ConnectionLookupSample.html ConnectionLookupSample] owned by the driver.
See the [uri ../bindings/tcl/docs/index.html#look-up-connections-across-both-legs {lookup example}].
}
        }
    }
    foreach method [lsort [info object methods $class]] {
        lassign [info object definition $class $method] args
        set synopsis [format {[cmd %s] [method %s]%s} $class_command $method [signature $args]]
        append page [format {[call %s]} $synopsis] \n
    }
    append page {[list_end]
}
    switch -- $name {
        Device {
            append page {[section {Read a listener from saved configuration}]
The [uri ../bindings/tcl/examples/adaptor/archive.tcl {complete Tcl example}] opens an
SCF as an authority. This excerpt uses [uri #load {device load}] to include the linked
pools, monitors and rules. [uri View.html#get {view get}] then reads the listener from the view.
[example {
set view [$device load -kinds ltm::Virtual -follow {default_pool.monitor rules}]
set server [$view get ltm::Virtual $folder/checkout]
}]
The saved listener has destination [const 2001:db8::10%0.443] and default pool
[const /Tenant/App/backend]. See [uri ../bindings/tcl/docs/getting-started.html#read-a-saved-listener-and-tls-association {the run command and fixture}]
and the [uri ../docs/design/object-model.html#observation-flow-diagram {shared observation diagram}].
}
        }
        Transaction {
            append page {[section {Review a pool change before admission}]
The [uri ../bindings/tcl/examples/adaptor/recover_reply.tcl {complete Tcl fixture}] stages a
pool-member ratio change to 5. This excerpt loads the baseline and verifies that the ready
preview leaves the fixture ratio at 2 and leaves the transaction without a run.
[example {
$tx load
set preview [$tx preview]
if {![dict get $preview ready] || [$tx run] ne {} || [$fixture ratio $pool $member] != 2} {
    error "Expected one ready draft and an unchanged fixture before admission"
}
}]
The fixture then drops one commit reply after the write. It reopens the original run and
prints [const {Recovered: committed}] and [const {Commit requests: 1}]. See the
[uri ../bindings/tcl/docs/getting-started.html#resolve-an-uncertain-pool-change {run command and expected output}].
}
        }
    }
    append page {[manpage_end]
}
    render $source [file join $destination $name.html] $page
}
append reference {[list_end]
[manpage_end]
}
render $source [file join $destination index.html] [string map [list {[manpage_end]} $reference] $content]
