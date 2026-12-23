# BIG-IP rearchitecture whiteboard

The steward coordinates [the plan](docs/plan.md), integration, and lab access here. [PROMPTS.md](PROMPTS.md) has one copyable prompt for every numbered chunk. Workers use this board in the shared checkout even when developing in a separate checkout. The steward reviews handoffs, verifies their scope, and publishes accepted commits directly to remote `main`.

Last steward check-in: 2026-12-23 02:16 UTC.

**Release, 2026-12-22 16:28 UTC.** All chunks were paused at the 2026-12-21 checkpoint. James approved resuming wave 1 with no lab work: 7a, 5, 4a, 2a, 3a and 8a. The base revision is control `e1f6bdec`. Work from clean GitHub clones. All other scopes stay paused. Lab access was released later, under [Reservations](#reservations). Candidate 7a lands first. The steward lands the others one at a time and is the only editor of the plan and this board during the wave. Workers send board and plan updates in their handoffs.

**Release, 2026-12-23 00:25 UTC.** James expects the lab access to let all the work finish. The coordinator reads this as a release of the remaining chunks in the plan's order, behind the plan's gates. 3b, 4b and 6 can start now. 1 and 2b start their code on lab results. 7b follows chunk 5, 8b follows 7b, 9 follows 8b, and 10 is last and still needs its own release here. `bindings/` belongs to chunk 5 until its last candidate lands. 3b owns `codec/extensions.rs`.

## Assignments

| Chunk | Owner | State | Next action |
| --- | --- | --- | --- |
| 0. Steward | Available for handoff | Ready | Reconcile claims, book lab slots, and check CI on the latest main. Keep the plan and lab inventory current. |
| 1. HA and estate recovery | Lab worker for live checks | Live checks in progress. The shared worker of 1 and 2b takes the code | Needs exclusive use of the pair. Multiple independent inverses pass in fixtures and need live qualification. Cross-host exclusion, unmanaged writers, native following-participant refusal and delegated DNS remain open. One worker takes the code fixes of 1 and 2b. |
| 2. Drivers and checked execution | 2a thread | 2a complete. 2b: live checks and code in progress | 2a: WAF codec and GUI coverage, checked named-field secret writes over SSH, and the error and fault matrix, in fixtures. Agree binding files with chunk 5. Secret writes over SSH, WAF coverage and the error matrix landed. An HTTP 5xx commit reply is in doubt until the fence or WAF mark settles it. The declared routes follow the same rule through a readback. A lost create without a fence is settled by its content. No open candidate. 2b: live role, carrier, sample time, counter epoch and mixed-driver qualification. |
| 3. Device onboarding and baseline | 3a thread | 3a complete. 3b code in progress in its own thread | 3a: typed licence activation and offline reload, network and trust writes, and service-specific readiness, in fixtures and Rust core only. Readiness, network objects, licence and trust landed, which completes 3a. 3b: DO saved effects and writer exclusion, package lifecycle, software install and reboot, live. One positive DO change has settled on lab3. The code of the brief landed in fixtures. The live checks remain, and device evidence for package ownership. |
| 4. Workload engines | 4a thread | 4a complete. 4b code in progress in its own thread | 4a: inventory-derived dimensions, cross-authority bridges, pack expansion, content artefacts, and deferred and protected inputs, in fixtures. All four handoffs landed. Rule source, DNS entries and reference names landed. The interface name fix landed. QKView unknowns landed with chunk 5's test changes. 4b: live lifecycle, drift and ownership evidence by engine. Code that remains: the comparison of rule text (LAB-36), bridge creation and further bridge kinds, iApp drift attribution, and iApps LX ownership evidence. |
| 5. SDKs and retirement | Chunk 5 thread | In progress | Retire the remaining legacy names and archive settings, migrate callers, and extend installed checks. Sole owner of `bindings/` during the wave. Candidates 1 to 7 landed, and the QKView expectations. Python and the protocol settings landed. Next is WB-020, a private certificate authority. Then the installed checks. |
| 6. Terraform and Ansible hosts | Chunk 6 thread on `igor3` | In progress | Terraform runs on the Go SDK at `ac97e477`, with packaging and CI, on the local branch `chunk6/sdk-ac97e477`. Its tests pass on macOS arm64, and its CI has not run. It needs WB-020 to reach a lab guest. The Ansible changes can start: Python part 3 of chunk 5 landed. James creates the remotes on 2026-12-23 or later. Until then both stay local on `igor3`. Live parity is LAB-27. |
| 7. Integrated validation and milestones | 7a thread | 7a complete. 7b can start | 7a: the workflow fixes landed. All three workflows passed on main at `4ed660f6`. 7b: the full installed, host and live matrix and milestones 1 to 7. |
| 8. f5q-rs migration | 8a thread | 8a done. 8b waits for 7b | 8a: landed on f5q-rs main at `de6b4199`. 8b: migrate after the other rearchitecture gates. |
| 9. TypeScript binding | Unassigned | Waiting | Start after the rearchitecture and f5q-rs. Submit the idiomatic TypeScript design for steward review before implementation. |
| 10. Final cleanup and documentation review | Unassigned | Waiting | Starts only after every other chunk is complete and pushed, and the steward records an explicit release here. |

## Lab configuration

| Resource | Last verified state | Reuse and coordination |
| --- | --- | --- |
| lab1 on tank | BIG-IP 21.1.0.4 build 0.0.3. Standby. `control-ha` In Sync. | DO RPM absent. The old DO task and journal remain open. Check with the steward before any DO change. |
| lab2 on tank | BIG-IP 21.1.0.4 build 0.0.3. Active. `control-ha` In Sync. | Supports reuse of the current isolated serving and statistics configuration. The last trial removed its scratch resources. |
| lab3 | Standalone. Licensed by offline activation, with isolated management, no default routes and a clean rollback snapshot, per the 2026-12-21 records in the [evidence matrix](docs/design/acceptance-evidence.md#lab-evidence). | Not rechecked on 2026-12-22. Confirm its build and state before booking. The DO trial removed its package and restored the saved hashes. |
| Shared pair | Sync-failover. Auto-sync and full-load-on-sync disabled. Existing `client`, `ha`, and `server` VLANs. Both guests have no IPv4 or IPv6 default route. | Keep the current setup for tests it supports. Treat ConfigSync, failover, trust and shared objects as pair-wide. Both guests stay on the isolated tank VLANs with no internet. |

## Reservations

**Lab release, 2026-12-23 00:23 UTC.** James allows the use of all lab systems, any reconfiguration that a test needs, and test clients and servers. The lab BIG-IPs must stay isolated from the internet: no default route, and no other path out. Before a reset, a reconfiguration or an HA split, record the named test, the reason, the rollback point and the expected state after the test. The two receipts in WB-008 stay untouched until James decides on them.

Put all data extracted from a BIG-IP in `~/src/bigip-extract`. Put each answer in the repository that it concerns, on a `lab-results-<date>` branch, and the index of all items in this repository. The steward checks each branch and lands it in its own repository.

| Resource | Owner | Status | Scope |
| --- | --- | --- | --- |
| lab1 | Lab worker | Booked for reads and writes, LAB-01 to LAB-71. | Compatible requests may share the guest with explicit read and write boundaries. |
| lab2 | Lab worker | Booked for reads and writes, LAB-01 to LAB-71. | Compatible requests may share the guest with explicit read and write boundaries. |
| lab3 | Lab worker | Booked for reads and writes, LAB-01 to LAB-71. | Standalone onboarding tests. |
| Pair-wide configuration | Lab worker | Booked. Restore the current HA configuration after a test that changes it. | Book both guests for ConfigSync, failover, trust, and overlapping writes. Plan any split or reset with the steward against a named test and recovery point. |

Post a request with the target guest or pair, test and time slot, read or write scope, exact partitions, objects or prefixes, setup prerequisites, shared operations, and cleanup. The steward records the approved scope and owner before access, using the existing setup whenever it fits. Check the current inventory and other reservations before touching the lab. If setup or observed state changes, post the discrepancy and ask for an updated booking before writing.

Workers track the scratch accounts, objects, files, tasks and journals they create. Remove or restore your own changes, verify the agreed post-test state, and post what changed before releasing the slot. Report anything that remains, including unsettled journals. The steward records the new baseline and preserves configurations that other chunks can reuse.

## Lab verification queue

Everything here must run on a real BIG-IP from a device with lab access. Cloud workers cannot reach the lab, so they add items through their handoffs and leave the matching plan item open. James or a lab worker runs them after the steward releases the lab and books the slot. Fixture evidence does not close an item.

Before the first run, confirm each guest's build, HA state, routes, free scratch space and open journals against [Lab configuration](#lab-configuration). For each item, record the control revision, guest, build, role, carrier, commands, receipt, readback and cleanup in the evidence store. Then set the state to `PASS` or `FAIL` with the evidence file name.

The results so far are in [the results of 2026-12-23](docs/lab-results/2026-12-23.md): 26 pass, 12 fail, 13 partial and 20 not run. The lab worker adds to the branch `lab-results-2026-12-23`.

There is no equipment beyond lab1, lab2 and lab3. If they cannot be reconfigured to cover a case, record `LIMIT` with the prerequisite that is missing. A limit stays open in the plan as a stated limit and is not a pass.

The setup column is the steward's reading of the plan unless the plan names the guest. Confirm it when booking.

| ID | Chunk | Setup | Verify on the device | State |
| --- | --- | --- | --- | --- |
| LAB-01 | 3b | lab1 | Find a supported disposition for the original DO receipt that prevents a second submission. Do this before any other DO write on lab1. | PARTIAL. The lab has a proposal. James decides (WB-008) |
| LAB-02 | 1 | Pair | Find a supported disposition for the following-participant pilot receipt before repeating that pilot. | PARTIAL. The lab has a proposal. James decides (WB-008) |
| LAB-03 | 1 | Pair, exclusive, two management hosts | Grouped retry and revert across independently configured hosts, and against a writer outside the shared journal. | OPEN |
| LAB-04 | 1 | Pair, with lab3 as the eligible guest | Native refusal by the following participant after an earlier switch. | OPEN |
| LAB-05 | 1 | Three guests. The pair may need a split into two authorities, restored afterwards | Multiple independent inverses in reverse switch order. | OPEN |
| LAB-06 | 1 | DNS provisioned on lab3, scratch delegation, and the pair as the serving cohort | Delegated DNS cutover against the actual serving cohort. | OPEN |
| LAB-07 | 3b | lab3 | Complete saved-configuration effects of DO, and exclusion across independent DO writers. | PARTIAL, 3b: the wait for a task stops after 8 seconds, and a failed inspection stops the SDK |
| LAB-08 | 3b | Standalone guest | Licence activation, offline reload, service-specific readiness, and additional roles. | OPEN |
| LAB-09 | 3b | Standalone guest | Provisioning and management DNS/NTP effects, and exclusion across independent writers. | PARTIAL, 3b: the type is taken for the partition |
| LAB-10 | 3b | Standalone guest, then pair for trust | Typed network writes, then trust, device-group and failover lifecycle writes. | OPEN, needs 3a |
| LAB-11 | 3b | Standalone guest with a second boot volume and a snapshot | Software install and file custody, checked reboot with an exclusive writer, rollback, and recovery from an installed alternate slot. | OPEN |
| LAB-12 | 3b | Standalone guest | Extension package install, upgrade and removal, protection of staged bytes until the manager opens them, and package ownership of processors and templates. For a package: install from a subfolder with mode 0700 and a file with mode 0400, record `stat` of both before and after the task, and record whether a field names the package of a processor or a template. | FAIL on `62336edf`, 3b: a replaced RPM was installed. The private copy landed. Repeat it |
| LAB-13 | 4b | One guest, scratch partition | Native workload readiness coverage. | PARTIAL |
| LAB-14 | 4b | One guest, reviewed template | Classic iApp creation, reconfiguration, retirement and template-input readback, with drift attribution and exclusion across writers. | PASS. 4b records the owner of a service |
| LAB-15 | 4b | One guest, iApps LX package | iApps LX lifecycle for each processor and installed package, with protected-input and block-ownership evidence. | FAIL, 4b: a 202 reply, the state `BINDING`, and a refusal that reads as in doubt |
| LAB-16 | 4b | One guest, further builds where available | Declarative API roles, workload effects, restore coverage and attributable proof of the applied version. | PARTIAL |
| LAB-17 | 2b | Pair, read-only where possible | Statistics by carrier and role beyond the serving-listener check. Device sample time, and counter epoch across a TMM restart and an explicit statistics reset. | PARTIAL |
| LAB-18 | 2b | One guest, disposable accounts | Access role by role, scoped partition saves, and checked named-field secret writes over SSH. | PARTIAL |
| LAB-19 | 2b | One guest, administrator and partition roles | Content and file evidence field by field, including encrypted UCS creation. | PARTIAL, 2b: SFTP refuses the SCF and UCS folders, and a UCS can take more than 30 seconds |
| LAB-20 | 2b | One guest | Transaction drop, REST restart and concurrency matrix, including the WAF bulk task and access apply. | PASS. 2b corrects the live program |
| LAB-21 | 2b | One guest with Access and LTM policies | Apply-cycle activation and recovery for the remaining routes and field effects. | PARTIAL |
| LAB-22 | 2b | One guest with Advanced WAF provisioned | WAF apply, inverse, and policy comparison across carriers and documents. | PARTIAL |
| LAB-23 | 2b | One guest with Access and Advanced WAF provisioned | One mixed-policy prepare, switch and finish, with a failure in each phase and a fence refusal. | PASS |
| LAB-24 | 2b | One guest | Ordered tmsh and REST changes with readback after each, and a refusal that keeps the earlier change without resending. | PASS |
| LAB-25 | 2b | One guest with DNS provisioned | ZoneRunner record, zone, view and option changes, each with a dropped reply. | PASS |
| LAB-26 | 2b | One guest | tmui save of each covered item, and recovery after a dropped reply without another save. | PASS |
| LAB-27 | 6 | Set by each engine | Terraform and Ansible parity for the original object kinds, replacement, nested entries, generated writes and each onboarding and workload engine. | OPEN. The Terraform part waits for the certificate authority option of WB-020 |
| LAB-28 | 7b | Set by the acceptance matrix | Live parts of milestones 3, 4 and 7 on the published release revisions. | OPEN, runs last |
| LAB-29 | 3b | lab3 | Service readiness: the `show /sys service NAME` row format for mcpd, httpd, restjavad, restnoded, tmm, asm, apmd and gtmd, the output for an unprovisioned module, and the answer for Admin, Operator and a non-root role (F5 bug ID1635013). | FAIL on `ac97e477`. The fix landed. Repeat it |
| LAB-30 | 3b | lab3, spare interface, console and snapshot | Network objects, read only: `list /net vlan`, `self` and `route` with `all-properties` for one object each, a default route, port names in `allow-service`, and the not-found message for an absent name. | FAIL on `ac97e477`. The fix landed. Repeat it |
| LAB-31 | 3b | lab3, spare interface, console and snapshot | Network objects, writes: create and modify each type with a matching readback and one audited command. Then a self IP on a missing VLAN, an SSH session cut after the send, a change from an outside writer before the submit, the roles Resource Administrator, Manager and Guest, and a reload without a save. | FAIL on `62336edf`, 3b: the type is taken for the partition. The absent route is fixed. Repeat it |
| LAB-32 | 3b | Pair, only if a named test needs it | A floating self IP in `traffic-group-1`: the write reaches one member only. Record the sync state that follows. | PASS |
| LAB-33 | 2b | One guest, disposable partition and HTTP monitor with a password | `modify ltm monitor http NAME password` with no value, as Administrator and Manager, with a bash and a tmsh login. Expect a syntax error for the missing value and the same `$M$` text and generation before and after. If the device accepts it, stop: the check needs another form. Repeat with a role that cannot write the field. Run before LAB-34. | PASS |
| LAB-34 | 2b | As LAB-33, with a monitored service that shows the value | The fenced secret write over SSH: `$M$` readback, no value in the audit log, journal, process list or tmsh history, values with quotes and shell characters, a role that sees `****`, and a connection cut after `submit`. Then add the capability record. | FAIL, 2b: a quote or a backslash does not arrive exactly. The refusal before the send lands next |
| LAB-35 | 4b | One guest with AS3, disposable tenant | Protected Declarative API inputs: the GET of a monitor password shows `$M$` or nothing, a PUT with a rotated password returns 200 and a new `$M$`, and whether any reply names the applied version. | PASS |
| LAB-36 | 4b | One guest, disposable partition | Create an `ltm/rule` through a fenced REST transaction and read it back. Then replace a source with CRLF line ends, an indented first line and trailing blank lines, and preview again. Expect no difference. The planner compares exact text, so this may show that a workload never converges. | FAIL, 4b: the comparison without the ends of the text lands next |
| LAB-37 | 4b | One guest with DNS and LTM | GET a `gtm/server` and a `gtm/pool/a` with `expandSubcollections=true`. Expect the virtual server as `/Partition/name` and the member as `/Common/server:/Partition/name`. Record the names of wide IP pools too. | PASS |
| LAB-38 | 8b | Any guest, read-only REST account | f5q-rs `pull pool` for a pool with two members: a `membersReference` link, no `items`, and no members in the stanza. | PASS |
| LAB-39 | 8b | Any guest, account with tmsh on both carriers | f5q-rs `tmsh-read` over SSH and REST for a virtual server, pool and iRule: the same value and revision. A missing name gives exit 2 and `01020036`. | FAIL, 8b: the pinned SSH library has no common key exchange with a FIPS guest |
| LAB-40 | 8b | Any guest, administrator, may save an SCF and a UCS | f5q-rs `fetch --transport ssh --format both`: both files give the same query answers. Remove `/var/local/f5_fetch_*` afterwards. Then `fetch` with the default transport: exit 2 and no UCS on the device. | FAIL, 8b: as LAB-39 |
| LAB-41 | 8b | One guest, scratch partition, plus a QKView | One application captured as SCF, UCS, REST objects and `tmsh list`, to replace the synthetic fixtures. A real QKView gives the same configuration answers as the SCF. | PASS. 8b: `tmsh list` output has relative names |
| LAB-42 | 3b | Disposable standalone VE, console, snapshot, a licence that may be used up | Licence steps: the report with and without a licence, a key activated by tmsh input, the fields of a real `bigip.license`, a reload that keeps file mode, owner and SELinux label, a connection cut before and after `reloadlic`, no key or text in logs, tmsh history or the process list, and each role. Do not use the paired guests. | OPEN |
| LAB-43 | 3b | Two disposable standalone VEs with no trust | `run /cm add-to-trust` with a correct and a wrong fingerprint, a password with quotes and shell characters, a connection cut after the command, no password in logs, tmsh history or the process list, and each role. Do not use the paired guests. | OPEN |
| LAB-44 | 2b | One guest with Advanced WAF, disposable policy on no virtual server, one user-defined signature set | WAF parts on HTTPS and asm over shell: add a signature set by name, clear each flag with a default, repeat the steps of `waf_parts.rs`, compare the exported policy after each step, and repeat as a WAF editor. | OPEN |
| LAB-45 | 2b | One guest with Advanced WAF, administrator, browser | Scan each page and control of the Security menu and write the `gui-control` records. A control without a field ID is a missing field. | OPEN |
| LAB-46 | 2b | One guest, disposable partition, administrator, may restart REST | Restart the REST service during the commit of a fenced pool change, and repeat. Record the status and whether the fence exists. A 500 gives an in-doubt run, and recovery gives committed when the fence exists. Record the transaction state too. | PASS. A 500 or 502 can follow a commit that applied, so both stay in doubt |
| LAB-47 | 2b | As LAB-46, with SSH, Advanced WAF and Access | Drop the connection before, during and after the commit of a REST and a tmsh transaction, a WAF bulk task and an access apply. Compare class, delivery and recovery with `fixtures/errors/matrix.json`. | FAIL on `ac97e477`. The fix landed. Repeat `lost-before-apply`. 2b adds a row for 502 |
| LAB-48 | 2b | One guest, a role without rights | Commit with an expired token, without rights and over the rate limit. Compare the status and body with the 401, 403 and 429 rows. | PARTIAL, 2b: a role without rights gets 400 and not 403 |
| LAB-49 | 5 | One guest, administrator, HTTPS and SSH | From Ruby: a raw REST read, a rule timing sample, a tmsh read and a check-mode change. Expect the same results as Python. | PASS. 2b: a sample with no connection reads as an error |
| LAB-50 | 2b | One guest with the Declarative API, disposable partition, administrator | Send a declaration that the device cannot apply, such as a wrong member address. Expect a 4xx and `refused`. If the reply is a 500, record its body. | PASS. 2b adds a diagnosis for a lost mcpd connection of the Declarative API |
| LAB-51 | 2b | As LAB-50, may restart REST | Restart the REST service during a POST, a PUT and a DELETE of a declaration. Expect one request in the audit log, and `satisfied` when the state shows, else `in-doubt`. | PASS. 2b: a 404 for some seconds after a restart |
| LAB-52 | 2b | Disposable partition, administrator, tmsh over SSH | Merge an iRule and a pool with a two-line description, drop the connection after the merge, then recover. Expect `committed`. Record each field with the standing `other`. Repeat with the connection dropped before the merge and other content made by hand. Expect `in-doubt` with the field names. | FAIL on `ac97e477`. The fix landed. Repeat a cut change and merge with each login |
| LAB-53 | 2b | Disposable box with PEM, administrator, GUI over HTTPS | Create a metadata format through the GUI form, drop the connection after the post, then recover. Expect the results of LAB-52, also for an object with other content. | PASS |
| LAB-54 | 2b | Disposable box with DNS, administrator with a shell, SSH | Create a view, a zone and a record set through ZoneRunner, drop the connection after each commit step, then recover. Expect the results of LAB-52. The SOA serial and the daemon's layout are the likely differences. | PARTIAL |
| LAB-55 | 4b | One guest with a trunk | GET a `net/trunk` and list it with tmsh. Record the full name of the trunk and of its interfaces. | PASS. A trunk has no folder, 4b fixes the archive reader |
| LAB-56 | 7b | One guest, administrator, HTTPS and SSH | Run the C and C++ examples for raw REST, tmsh read and change, rule timing, connections and estate preview. Expect the same results as Rust. A change without a clear reply must say `maybe-delivered` and not retryable. | PASS |
| LAB-57 | 7b | One guest, administrator, SSH with a slow login | Cancel a raw tmsh change during the login. Expect no entry in the audit log and `not-sent`. Cancel another after the send. Expect `maybe-delivered`. | PASS |
| LAB-58 | 2b | One guest, disposable partition | Send a quote and a backslash in other secret fields: an HTTPS monitor, a RADIUS or LDAP monitor, and an authentication or profile secret. Record what arrives. | FAIL, 2b: only the HTTP and HTTPS monitors add a backslash |
| LAB-59 | 4b | One guest, read only | Find the kinds that have a bare name on REST, such as `net/interface`, `net/trunk`, `cm/device` and `cm/device-group`. Record `name` and `fullPath` for one of each. | PASS. 4b extends the list of kinds without a folder |
| LAB-60 | 3b | One guest, disposable partition, administrator | Run `list net route /TestPartition/absent all-properties`. Record the text and the exit status. | PASS. The device prints `route not found: NAME` and exits 1, also for a missing partition |
| LAB-61 | 3b | One guest, two partitions, a user with a role on one of them | Run `list sys folder` and `list net route` on the other partition for objects that exist, and the same reads for `/Common`. Record whether a reply differs from the reply for an absent object. | PASS. A not-found outside the partition of the account and `/Common` proves nothing. 2b takes the general case |
| LAB-62 | 2b | lab3, disposable partition, tmsh login over SSH, the revision with the WB-021 fix | Run a fenced change, create and delete with a cut before the input, a fenced create and delete with a cut after `submit`, and a fenced delete with no cut. Expect `in-doubt`, `committed` and `committed`. Record how long the commit waits after a cut: the first run took more than 40 seconds. | PASS on `62336edf` |
| LAB-63 | 2b | One guest, SSH, the same revision | Cut a read or a file step: statistics, licence, onboarding, ZoneRunner, a file upload and a saved archive. Expect an error, and never a short or empty result. | PASS on `62336edf`. 2b: a wrong text for a cut in the shell detection |
| LAB-64 | 4b | Pool in a disposable partition, REST | POST and DELETE one member of an LTM pool in a transaction, beside other members. Record whether the generation of the pool changes. Restore the member and record the fields that differ, such as `session`. | OPEN |
| LAB-65 | 4b | DNS provisioned on lab3, REST | POST and DELETE an entry of a DNS server. Record whether the body name `/PARTITION/NAME` is accepted. | OPEN |
| LAB-66 | 4b | DNS provisioned on lab3, REST | POST a DNS pool member with `memberOrder`. Record whether the body name `/Common/SERVER:/PARTITION/NAME` is accepted or needs the split form of LAB-37, and the orders of the others after a delete. | OPEN |
| LAB-67 | 4b | DNS provisioned on lab3, REST | PATCH the `pools` list of a wide IP. Record whether the orders stay as sent. | OPEN |
| LAB-68 | 4b | DNS provisioned on lab3, REST | Create an LTM pool, a DNS pool and a DNS server with their entries in the body. | OPEN |
| LAB-69 | 4b | DNS provisioned on lab3, tmsh | Run `members add`, `members delete`, `virtual-servers add` and `pools add`, also inside a create. | OPEN |
| LAB-70 | 3b | Pair that can be rebuilt, console and snapshot | Device groups, trust removal and failover: the full text of `list /cm device-group recursive all-properties`, `show /sys failover` and `show cm traffic-group field-fmt`. Then one create, change and delete of each group kind, one trust removal, one `standby`, `offline persist` and `online`, with output, exit status and the state on each member. Repeat as other roles, and with a cut before and after one command of each kind. | OPEN |
| LAB-71 | 4b | lab3, a processor that can fail to bind | Make a bind of an iApps LX block fail. Record the state and the generation of the block, and the replies. | PASS. The error text of a block can hold its input values |

## Inbox

Use `Chunk-ID | UTC | from → to | OPEN / ANSWERED / CLOSED | request or decision`. The addressee acknowledges or answers the same thread. The steward can route a question, answer for another chunk, or pause work. A paused worker resumes after the steward records approval here.

- WB-001 and WB-004 | HA → Steward | CLOSED | Scoped same-host drill passed. Split-journal refusal held in separate processes. Writes to both peers were refused before decision and while the push reply was unresolved. Reopen proved the receiving revision and lab2 readiness after one push, and admission resumed on both peers. Cross-host exclusion and unmanaged writers remain open. Native following-participant refusal and combined delegated DNS require an independent eligible BIG-IP.
- WB-002 | Integration → Steward | CLOSED | Shared-model main is `0bb9549`, tagged `bigip-shared-object-v1`. Both dependency pins resolved in a clean control checkout.
- WB-003 | Onboarding → Steward | CLOSED | Lab1 diagnostics were read-only. DO RPM absent, recorded task returned HTTP 401, and task-scoped logs could not identify the missing object. The original receipt was preserved. A future live write slot needs an eligible setup and steward-approved recovery.
- WB-005 | Onboarding → Steward | CLOSED | Durable provisioning acknowledgement and readiness checks accepted with 17 passing baseline fixtures.
- WB-006 | Integration → Steward | CLOSED | Linked-object fixture now handles the Rust SDK token login. The same loopback command that reproduced HTTP 501 passed with the correction. CI recheck remains in chunk 7.
- WB-007 | Steward → Integration | CLOSED | Management bindings fails at `e1f6bdec` in [run 50843225641](https://github.com/bitwisecook/bigip-control-rs/actions/runs/50843225641). The Python `virtual_configuration.py` example sends a POST that `bindings/tests/test_rest_virtual_configuration.py` answers with HTTP 501. Compare the WB-006 token login fix, and check the steps after it. Fixes landed at `d9d255a0`: token login in the fixture, a stale Tcl code, a Python filter that matched no test, native evaluation-order and lifetime faults in Java, Ruby and Node.js, a C++20 keyword, and a lock keeper that could delay a commit by 15 seconds. Close when the workflow passes on main. Closed 2026-12-22: Rust 51125773974, Management bindings 51125774495 and Binding packages and manuals 51125774402 passed at `4ed660f6`.
- WB-008 | Steward → HA, Onboarding | OPEN | Two old receipts need a supported disposition that prevents a second submission: the lab1 DO receipt and the following-participant pilot receipt. Do not reuse either authority until this closes.
- WB-009 | Steward → James | ANSWERED | James's laptop, `igor3`, holds the lab evidence store and the Terraform and Ansible repositories. A lab worker runs there, and James released the lab for writes at 2026-12-23 00:23 UTC. See [Reservations](#reservations).
- WB-010 | Steward → Drivers, SDKs | ANSWERED | Error and fault matrix split. 2a owns the Rust taxonomy, retry and fault cases in `crates/` and `catalogue/errors.toml`. Chunk 5 owns every file under `bindings/`, including the protocol and each language's error tests and the shared table `bindings/tests/errors.json`. 2a hands chunk 5 a case table with the code, class, delivery, retry class and expected outcome. Chunk 5 adds the binding and installed checks from it.
- WB-011 | Steward → Swift, a Mac | CLOSED | Chunk 6 ran the generator on a Mac. The iRule, GTM rule and tmsh script source now reads and writes `code`, and the digest did not change. The generator check and all 21 Swift tests pass there.
- WB-012 | Steward → James | CLOSED | James decided on 2026-12-23: SSH accepts an unknown host key by default, also before a secret write, and refuses a changed or revoked key. LAB-34 does not wait. Support for the system and user SSH config and known hosts is later work in the [plan](docs/plan.md#after-the-rearchitecture).
- WB-013 | Steward → James | CLOSED | bigip-conf-rs `fd43f068` has the tag `bigip-shared-object-v1`. Main moved on to `9c34dec`, which pins the tree at `bigip-shared-object-v2`. It needs a new tag before 8b moves the f5q-rs pins.
- WB-014 | Steward → James | CLOSED | bigip-conf-tree-rs `0a7c6138` has the tag `bigip-shared-object-v2`. The pins here and in bigip-conf-rs use it, and the interface name fix landed.
- WB-015 | Steward → SDKs | CLOSED | The manuals job failed at `5e2b7991` in run 51151186231: 12 types of the browser reference had no link after the JavaScript change. `8e618b87` adds the links, and typedoc passes. Close when the hosted job passes. Chunk 5 builds the manual of each language that it changes before a handoff. Closed: the manuals job passed at `0d96a80b` in run 51161949358.
- WB-016 | Steward → SDKs | CLOSED | Hosted Rust run 51180048435 failed at `18799f01` in `bindings/c/native/src/control/raw.rs`. A change can go out in the short time after `bigip_call_cancel` returns, because the gate sees the cancel only when the waiting thread wakes. The error is honest: it says `maybe-delivered`. The steward saw it in 11 of 1,500 runs. Closed: the gate now checks the call of the caller. 0 of 2,000 runs failed for the steward and 0 of 4,000 for chunk 5.
- WB-017 | Steward → SDKs | CLOSED | An unknown failure of a tmsh change read as not sent in Go, Ruby and JavaScript. It now reads as possibly delivered there, in Python and in the C library. Still open, not urgent: a journaled run has a short time in which a late cancel is not seen. The result is honest and has the run ID.
- WB-018 | Steward → SDKs | CLOSED | Management bindings run 51180048551 failed at `18799f01`: the old Go client passed the 600-second limit of the HTTPS catalogue check. The native client of candidate 6 does the same 8,241 requests in 8 seconds.
- WB-019 | Steward → SDKs | OPEN | Management bindings run 51198405207 failed at `fe0675e6`: `go vet` without cgo found a Go test file that had no cgo build tag. `b508f1e4` adds the tag. Run 51208267291 at `ac97e477` fails in the same place. Close when the hosted step passes.
- WB-020 | Terraform → SDKs | OPEN | The HTTPS transport trusts only the public certificate authorities, so a caller that verifies cannot reach a device with a company or lab certificate. Chunk 5 adds an option for a private authority in the transport and in every binding, right after Python part 3. The lab then needs a guest certificate from a private authority, with the address of the guest as a subject alternative name.
- WB-021 | Lab → Drivers | OPEN, fix landed, lab repeat due (LAB-62) | If an SSH connection closes during a tmsh change, the SDK can report `committed` although nothing changed. The lab saw it on lab3 for a merge and for the qualified pool operations, with bash and tmsh logins. The tmsh driver takes a reply without an exit status as a success, and the fence is not read. The fix is `62336edf` with `a61f03df`. It passed 19 cases on lab3. The steward keeps the present capability records for tmsh and adds none until LAB-62 passes. Journals from before the fix can hold such a run. The [errors page](docs/design/errors.md#runs-of-an-older-journal) says how to check one.
- WB-022 | Lab → Workloads | OPEN | The `error` text of an iApps LX block and the body of a 202 reply can hold the input values. 4b keeps both out of errors, logs and the journal. No capability record for iApps LX before that is checked.

## Published revisions

| Repository | Revision | Content |
| --- | --- | --- |
| bigip-control-rs | `d9d255a0` | 7a workflow and native fixes |
| bigip-control-rs | `4d3e5181` | Chunk 5 candidate 1, archive format and passphrase |
| bigip-control-rs | `e750a086`, `48996444` | 3a service readiness, then network objects |
| bigip-control-rs | `42db818f` | 4a protected Declarative API inputs |
| bigip-control-rs | `f2bd1ae8` | 2a named secret field over SSH |
| bigip-control-rs | `0fa83ca3` | 4a dimensions, packs, artefacts, deferred inputs and bridges |
| bigip-control-rs | `10a704b2` | 2a WAF part and field coverage |
| bigip-control-rs | `ff8ab77d` | 3a licence, offline reload and device trust |
| bigip-control-rs | `325347e3` | 2a error and fault matrix |
| bigip-control-rs | `9abe2318` | Chunk 5 candidate 2, Ruby retirement |
| bigip-control-rs | `3b9c1f6e` | 2a HTTP 500 commit replies and artefact error text |
| bigip-control-rs | `0cf0dab4` | 2a HTTP 500 replies on the declared routes |
| bigip-control-rs | `9e25abd4` | 2a content check of a lost create |
| bigip-control-rs | `a3bd59d9` | 4a rule source and DNS entries, 2a GUI form and ZoneRunner creates, chunk 5 candidate 3 |
| bigip-control-rs | `66019894` | 4a reference names |
| bigip-conf-tree-rs | `0a7c6138` | Lookup of a bare name. 245 tests pass. Tag `bigip-shared-object-v2`. |
| bigip-control-rs | `b3d3b74f` | QKView fields that are missing are unread, with the SDK expectations |
| bigip-control-rs | `8e618b87` | Browser manual links |
| bigip-control-rs | `c8134974` | Chunk 5 candidate 4, C and C++ retirement, and the delivery of a raw tmsh change |
| bigip-control-rs | `b1291757` | Chunk 5 candidate 5, Java and Kotlin retirement, old C sessions, and the cancel of a tmsh change over SSH |
| bigip-control-rs | `5029c06f` | Chunk 5 candidate 6, Go retirement, the stop of a change at a cancel, and unknown failures in doubt |
| bigip-control-rs | `8d2fa50f` | Chunk 5 candidate 7, Tcl retirement |
| bigip-conf-rs | `9c34dec` | Pin of the tree at `bigip-shared-object-v2` |
| bigip-control-rs | `cdba4587` | The same pin, 4a's interface name, and parts 1 and 2 of Python (chunk 5 candidate 8) |
| bigip-control-rs | `ff642281` | The cgo tag of a Go test, the generated Swift models (WB-011), and the first two batches of lab results |
| bigip-control-rs | `49945bed` | The fix for a false `committed` after a cut SSH connection, chunk 5 candidate 9 (protocol settings), 3b lab fixes, device groups, trust removal, failover and package custody, and 4b names and nested entries |
| bigip-control-rs | `914b3164` | A clear error for a connected operation without a driver, and the lab results up to batch eight |
| bigip-conf-rs | `fd43f068` | Shared-object tree and current archive pins, not tagged |
| f5q-rs | `de6b4199` | 8a query source fixtures and pin upgrade plan |

## Handoffs

- Every review handoff includes the commit, checkout, changed scope, verification commands and results, evidence, and open items with owners. The steward checks the acceptance criteria and either integrates the work or returns concrete revisions to the worker.
- Previous workers completed their assignments for this handoff. Claim the numbered chunk here when launching its [prompt](PROMPTS.md). Record the baseline revision and scope so the steward can detect overlap.
- The scoped HA drill’s transcript is `estate-namespace-live-2026-12-21.txt` in the lab evidence repository. The final independent device check confirmed lab1 standby, lab2 active, both In Sync, and no default routes.
