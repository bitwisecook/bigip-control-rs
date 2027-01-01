# Estate definition

This page is part of the [design](workspace.md). The [language manuals](../../bindings/README.md) describe the functions that are available.

[Examples in each language](estate-languages.md) · [Estates and releases](planning.md) · [Application schema](application-schema.md) · [Native types](native-types.md) · [Workspace](workspace.md)

An estate definition is a set of objects that describes topology and placement.
The estate planner, the application planner and bigip-report share this model.

The builder, callback and rule examples on this page describe the design.
Check the installed binding before using them. Java can
[preview a manifest with readers for each authority](../../bindings/java/docs/getting-started.md#compare-a-checkout-manifest-with-saved-configuration)
and [rehearse grouped changes in memory](../../bindings/java/docs/getting-started.md#rehearse-checkout-publication-and-rollback).
[Swift](../../bindings/swift/docs/getting-started.md#plan-and-preview-an-estate)
and [Kotlin](../../bindings/kotlin/docs/application-and-estate.md#preview-an-estate)
also expose release planning and connected manifest previews. Swift can
[stage checked device drafts](../../bindings/swift/docs/getting-started.md#rehearse-a-checked-estate-stage)
with a durable journal. The Swift stage currently covers direct device
participants. A connected deployment that coordinates HA and DNS requires a
binding with those estate routes.

Three things are separate:

| Thing | What it is | Who owns it |
|---|---|---|
| **Definition** | An `Estate` and its items: devices, the network from ports up, links, translations, and the metadata of the user on each item. The user can change it at any time. | The program of the user |
| **Snapshot** | The definition after all its functions gave an answer, with indexes. It does not change. The planners ask their questions here. | The Rust core |
| **Text** | One line for each item, in Tcl syntax. It is a helper, and the planners do not use it. | The user stores it and reads it back |

```mermaid
flowchart LR
  code[Program of the user] --> definition[Definition]
  text[Text] <-. helper .-> definition
  definition --> snapshot[Snapshot]
  functions[Functions of the user] -- answers --> snapshot
  snapshot -- questions --> functions
  snapshot --> estate[Estate planner]
  snapshot --> application[Application planner]
  snapshot --> report[bigip-report]
```

## Use one estate definition across planning and reporting

The author supplies authorities, topology and [placement](../glossary.rst#term-Placement) rules. The planner uses their relationships to select a deployment scope. A connected adaptor supplies observations only when an operation asks it to read.

<a id="estate-definition-flow-diagram"></a>

<!-- diagram: linked plan-flow -->

![Desired resources enter the estate planner. Qualify the preview before admitting checked execution.](../guides/plan-flow.svg)

[Try the checkout estate](../../bindings/python/docs/estate-deployment.md) · [Build a topology in Python](../../bindings/python/docs/estate-deployment.md#build-a-topology-in-python) · [Diagram source](../guides/plan-flow.dot)

<a id="estate-definition-worked-example"></a>

Run the fixture with the Python binding installed. It reports `create` for a versioned absence and `blocked` for unknown evidence.

```bash
python bindings/python/examples/estate/observed_object.py
```

Use the [checkout estate walkthrough](checkout-workload.md#estate-placement) to map the edge and DNS authorities to their writers and native objects. Its [timeline](checkout-workload.md#checkout-timeline) follows prepare, publication and recovery.

## Map DNS publication to the HA listener

The [shared checkout topology](../guides/estate-topology.svg) follows the
client. The client looks up `checkout.example.net`, then connects to the
LTM listener. The planner follows the dependencies in deployment order.
It prepares the LTM resources first and permits DNS publication only
after the listener is ready.

In the [checkout manifest](../../fixtures/estate/checkout-rehearsal.json),
`sites[].listener` identifies `east:ltm/virtual:/Common/checkout`.
`sites[].dns_member` identifies the server virtual entry
`dns:gtm/server/virtual-servers:/Common/checkout-east`. Its `requires`
list points to the LTM listener. The A pool requires that DNS entry,
and `publication` identifies the Wide IP that requires the A pool.

In an HA deployment, give the LTM pair one configuration authority, with
a designated writer and the other member as its ConfigSync peer. Keep the
DNS member tied to the service listener address that the traffic group
serves. The writer's management address identifies where to send the
change. The traffic group determines which LTM member serves the listener.
Use the [sync-group readiness checks](layers.md#sync-groups) before changing
DNS publication on its own authority.

The diagram shows the intended HTTPS path. The fixture has one LTM member
and a TCP listener at `192.0.2.10:443`. It checks dependency order and
compensation. Peer convergence, TLS and client traffic need separate
[connected evidence](checkout-workload.md#add-an-ha-pair).

## Small and large estates

An HA pair is three items. A site, a role, a link or a network is not necessary.

```python
estate = Estate("office", [
    Device("lb-a", address="10.20.0.2"), Device("lb-b", address="10.20.0.3"),
    Group("lb", members=["lb-a", "lb-b"], sync="automatic"),
])
placement = estate.snapshot().place("wiki", "lb", address="10.20.1.15")
```

`place` accepts the name of a group or a device in place of a role, so this estate has no role.

A large estate uses the same items. The program makes them in a loop from the table, API or inventory of the user. A building block is an ordinary function that returns items, such as `ha_pair` in the [examples](estate-languages.md). The library reads no table and has no table format.

| Architecture | Items that describe it |
|---|---|
| One device, or an HA pair | `device`, `group` |
| Active/active pair with traffic groups | `group -serving active-active`, with a floating `interface` for each traffic group |
| LTM and GTM at two data centres | One LTM `group` for each `site`, one `group -configures gtm`, and `link dns edge -carries dns` |
| A pair for lab and test, and a pair for production | A label `environment` on each group, and `role -by environment` |
| A pair for each project | A label `project` on each group, and `role -by project` |
| A partition, a VLAN pair and a route domain for each customer | One `space -route-domain`, one `role -folder -space` and the `network -vlan` items for each customer |
| GTM and LTM on the same devices | One `device` in an LTM group and in a GTM group |
| L4 tier before an L7 tier | Two roles and `link edge app -within site` |
| Anycast before a tier | `route -via edge -source bgp -advertise address`, with `-within` for the sites that have the address |
| L2 load balancing to N devices of a site | `link edge app -within site -same-address` |
| Applications that share an address | `link edge app -by host`, and `role edge -tls pass` |
| Four tiers with thousands of devices | Four roles with `-count`, `-per` and `-spread` |
| Two tiers on one cloud device | Two roles for the same devices, and `link -over virtual` |
| Own public addresses on each cloud device | `role -address`, with one `nat` for each address |
| Firewalls on both sides of BIG-IP | `device -kind firewall`, `zone`, `nat`, `route` |
| Shared SNAT layer | `group -floating` for each egress pair, `snat -at`, and one label that the pair and its devices share |
| Cloud networks | One `space` for each VPC or VNet, `nat` for public addresses, `group -sync none` with the addresses of each member |
| The same private addresses in two companies | One `space` for each company, and `nat` between them |
| Tenants on one chassis | The label `chassis` on each tenant, and `limit -per chassis` |
| Hundreds of shops | One statement of the user for each shop, such as `shop leeds -region eu` |
| Folders that another tool owns | `folder -owner`, with a management mode |

## Core items and examples

The core has only the facts of the network and of BIG-IP, and the metadata of the user on each item. Groups, buckets, roles and capabilities are not core items. The library gives each one as an **example**: a statement that expands into labels and functions on core items. A user can use the examples, change them, or make concepts of their own in the same way.

| Example | What it expands into |
|---|---|
| `capability dns -devices {…}` | The label `capability.dns` on each device, and a `-where` function that tests it. A default function can also set it from the provisioned modules. |
| `role edge -capabilities {http2 dns}` | A selector: the devices whose capabilities contain the set |
| `bucket b1 -devices {…} -by rack` | The labels `bucket` and `rack` on the devices, and a `-choose` function: units in the same bucket, each in a different rack |
| `tier t2 -as pool` | A link from tier 1 to tier 2 of a named shape |

A **selector** is any item that answers the placement questions: `-where`, `-count`, `-prefer`, `-choose` and `-address`. A role is the example of a selector. In the rest of this page, `role` means a selector of this example.

**Link shapes.** A link becomes configuration by a named shape: `pool` (the far devices are pool members), `l2` (the same address, L2 load balancing to the far devices), `route` (the far devices are next hops), `wide-ip` (GTM answers with the far devices). A `-targets` function does the rest.

### The network

The definition goes down to the physical network and builds up from it. Each item can have labels and data of the user.

| Item | Meaning |
|---|---|
| `port` | A port of a device, with its name, speed and trunk |
| `physical_link` | A cable between two ports. `link` is the path of traffic, not a cable. |
| `vlan` | A VLAN, its tag, and the ports or trunks that carry it |
| `interface` | An address on a device, its VLAN, and its MAC address. On VE the MAC ties a NIC of the hypervisor to a port name. An L2 pool member is found by its MAC. |
| `network` | An address range, and its name, space, VLAN, site and zone |
| `address`, `alias`, `fqdn` | An address, another address of the same endpoint, and a host name with its addresses |
| `route`, `routing` | A static route, and a routing protocol with its peers, such as BGP or OSPF |
| `zone` | A set of VLANs that a firewall treats as one, such as internet, DMZ, internal or servers |

The network items give DO, Ansible, Terraform and the native baseline what they need to set up a device, and give the planners what they need for placement.

### All items

| Item | Meaning |
|---|---|
| `space` | A range in which each address has one meaning: a VRF, a VPC, a tenant or the internet. `-route-domain` gives its number on the devices. |
| `site` | A location. Each device of a site gets the labels of the site. |
| `network` | An address range, and its name, space, VLAN, site and zone |
| `device` | Equipment that traffic goes through. `-kind` is `bigip` if it is not set. Only a BIG-IP has configuration that a plan can change. Its facts, such as the software version, the modules and the HA state, come from the device, and each function can read them. |
| `group` | A BIG-IP device group: devices that share configuration or that replace each other, the members, who writes, how they synchronise and how they serve. `-floating` is the address that the active member has. This is a fact of BIG-IP, not the `group` example. |
| `role` | The example selector: a job that devices do, the conditions for it, and how many units an application gets. It also gives the folder and the space for the objects of the application. A device can have more than one role. |
| `link` | Traffic that goes from some devices to others. Each end is a device, a group or a selector. `-as` gives its shape, and `-by` says what selects the far end: the address or the host name. |
| `route` | The next hop for an address range. `-into` gives the space after that hop. `-within` limits it to some sites. |
| `nat`, `snat` | A translation of destination addresses, and a translation of source addresses |
| `dns-zone` | A DNS zone, who answers for it, and the space of its addresses |
| `interface`, `listener` | An address on a device, and an object that gets traffic there. A read of the device can supply both. |
| `folder` | Configuration that another tool or team owns |
| `custom` | A thing whose meaning only the user knows, such as a range of addresses. It has a kind with a namespace, such as `acme/vip-pool`, a name, a version, labels, and the devices, groups or roles that have it. |
| `limit` | Capacity that devices share, or how many of them can change together |
| `rule` | Functions of the user that examine each device, placement or change |
| `lookup` | A function that answers one sort of question for the full estate |

These rules apply to all items:

- Devices, groups and roles have their names in one set. Thus a link, a route or a translation can refer to each of them with one name.
- A label is a name and a value, such as `rack` and `r1`. Site, region, rack and chassis are all labels, so `-per`, `-within` and `-spread` accept any label.
- If a role has more than one condition, a device must match all of them.
- An item knows its origin, such as `estate.py:42`. An error message gives the origin of each item that is wrong.
- The estate contains no credentials. The `connect` lookup gives the connection for a device.

## Functions of the user

The user can put a function at these points:

1. **Before the definition.** The definition is a program, so all its code is available.
2. **In place of a value.** The address, the version, the labels or the capacity of a device can be a function. It gets the name of the item, and returns the value.
3. **At a later decision.** The core asks a question when a planner must know the answer.

| Question | The function gets | The function returns |
|---|---|---|
| Value of an item | The item, with its other values | The value, or nothing |
| `role -where` | A device | True if the device has the role |
| `role -count` | An application, a role and a part, such as a site | How many units the application gets there |
| `role -prefer` | A unit and its free capacity | A score. The highest score is first. |
| `role -choose` | A part, its address and all its possible units | The names of the units to use, or nothing |
| `role -address` | A unit | The address that the application has on that unit, or nothing |
| `link -targets` | A device at the start of the link | The devices that it reaches |
| `route -next` | A flow | The next devices |
| `nat -translate` | A flow from the outside | The endpoint on the inside |
| `nat -publish` | An endpoint on the inside | The endpoints on the outside |
| `snat -choose` | A flow | The new source address |
| `dns-zone -records` | A host name | Its addresses |
| `rule -device`, `-placement`, `-change` | A device, a placement or a change | A message for each fault, or nothing |
| `lookup services`, `lookup names` | A port, an address | A service name, a host name |
| `lookup identify` | An observed device | The name of the device in the estate |
| `lookup connect` | A device | A connection |

A function can read a CSV file, NetBox, Infoblox, ServiceNow, AWS, Azure or Consul. The library does not see the difference.

**The functions run only in the program of the user.** The core never calls into another language. It returns all the questions that it has at that time, and then stops. The binding calls the functions, and sends the answers with the next request. It also keeps the functions of the items that a statement of the user returns. The user sees only `estate.snapshot()` and the result.

This has four results:

- A function can be asynchronous where the language supports it. A binding can also answer a full batch with one query.
- A function gets each question one time, so a planner always sees the same answer in one snapshot.
- The plan digest contains the answers. Thus a changed answer makes only the affected plans invalid.
- A saved snapshot is the definition and its answers. Another program, a browser or bigip-report can use it without the functions.

A function can also take fixed arguments before the question, such as `partial(ring, "stable")` in Python or `ring.With("stable")` in Go. One function can thus serve many roles.

## Text

The text has one statement on each line. A statement has a word, a name, and options with values. Braces hold a list or a set of labels.

```tcl
estate shops
space internet
space corp

# The devices of a site are in its block.
site east -labels {region eu} {
    device east-app-1 -space corp -address-from management -labels {job app rack r1}
    device east-app-2 -space corp -address-from management -labels {job app rack r2}
}

role app -labels {job app} -where {ring stable} -count 2 -per site -spread rack -prefer headroom
shop leeds -region eu -inside 10.1.0.0/25 -outside 203.0.113.0/25
```

The text is Tcl, because bigip-report already uses Tcl and its syntax is small. All languages read it as data. The reader runs no code, opens no file and imports no module.

**Names of functions.** The text holds the name of a function and its fixed arguments, but never its code. The user keeps the functions with the text in the way that suits their project. To read the text, the user gives the functions:

```python
text = estate.dumps()
same = Estate.loads(text, functions=[management, ring, headroom, shop])
```

- `-where`, `-prefer`, `-records` and the other options in the table above take a function.
- Each option that holds a value has a second form for a function. `-address-from management` is the function for `-address`.
- A fixed argument is always a string, because text cannot show its type. The writer refuses other types.
- The writer refuses a function that has no name, such as a lambda, and gives its position in the source.
- The writer refuses two different functions that have the same name.

**Statements of the user.** If a word is not an item, the reader looks for a function with that name. In the text above, `shop` is a function of the user. It gets `leeds` and the options, and returns items. The definition keeps the short statement, so the text stays short when the user writes it again.

**Tcl programs.** A Tcl interpreter can run the same text as a script, because each word is also a command. In an interpreter, the text can also contain `foreach`, `if` and `proc`. The data reader refuses such text and tells the user that it is a program. bigip-report has a Tcl interpreter, so it accepts both.

**Writer.** The writer gives each item one line, in the order of the definition. A change to one item thus changes one line in version control. Read and write again, and the text is the same. The writer sorts the labels, and does not keep comments or blocks.

**Errors.** The reader gives the line, the problem and the permitted options. It reports all missing functions together.

## Kinds of the customer

[External workload backends](external-backends.md) use estate provider and network scope to resolve pool member sources.

`Item::Use` expands a statement of the customer into built-in items, and it stays. A kind or a relationship of the customer that must stay in the snapshot also has its own registration. One box that serves L4, TLS, WAF and DNS has one device identity with four assignments. A placement resolves the serving group, the authority and its sync domain, the writer and the principal, the traffic role, the address space and the scope of ownership separately. Return paths, the use of `/Common`, reachability of tenants and naming conventions are configured policy. Structural integrity, authority and the prerequisites of evidence stay in the core.

| Extension | Example | Semantics |
|---|---|---|
| Definition helper | `shop leeds` | It expands into ordinary items |
| Typed extension of a kind | A lifecycle record on a device | It adds facts to an identity that exists. The pack declares the type, units, version, provenance and visibility. |
| Kind or relationship of the customer | `acme/vip-pool`, `acme/failure-domain`, `acme/served-by` | It has its own identity, schema, typed references and stored form. The pack declares which standard meaning it exposes for indexes, and which handler reads it. A relationship gets no forwarding or replication semantics until it is registered. |
| External resource or action | An IPAM reservation, a firewall change, a DNS publication | It has a provider, a qualified footprint, a durable receipt, verification and recovery. The plan admits it as explicit work. |

The `custom` item is the first form of a kind of the customer. Its facts are labels, and `-on` is its only relationship. Each unit in a question has the things that are on it, so `role -prefer`, `role -choose` and `rule -placement` can use them. Typed fields and other relationships are not there yet.

```tcl
role edge -choose {has-range public}
custom acme/vip-pool web -version 1 -labels-from ipam -on edge-2
```

- IDs of kinds, relationships and operations have a namespace and a version.
- A saved snapshot keeps and shows custom data without the code of its provider. A decision that needs a schema or handler that is not available reports that dependency and its scope. Other decisions continue with their own complete inputs.
- Each conclusion keeps its provenance and the versions that it depends on, so a change of inventory makes only the affected plans invalid.
- A customer estate needs a new adaptor binding only for new device behaviour or a new route of observation. External deployers stay authoritative for their closed scope, and use the same attempt and inspection contract.

## How the core stores the graph

The snapshot gives each device a number. It then holds these indexes:

| Index | Contents | Reason |
|---|---|---|
| Sets | One bit for each device, for each label value, group and role | The planner finds "application devices in site east" with one AND operation. |
| Units | Each group, and each device that has no group | On this page, a unit is the smallest thing that the planner can select, not the commit group of a [transaction](layers.md#the-parts). It is a [binding](planning.md#interchange-between-planners). |
| Links | One rule for each link, and never a list of pairs | 100 sites with 8 edge devices and 100 application devices have 80,000 pairs, but one rule. |
| Address planes | For each space: networks, routes, translations and listeners, by prefix | The longest prefix applies, as in a router. The same address in two spaces cannot become confused. |
| Authorities | The writer, the members and the folders of each unit, for LTM and for DNS | One device can be in two groups that have different writers. |
| Answers | Each question and its answer | A saved snapshot gives the same plan without the functions. |
| Origins | The place of each item in the source | Errors and plans can refer to the line that the user wrote. |

The core has no fixed list of tiers. The order of the tiers comes from the links, and the user can set `-tier` for a drawing.

## Questions that the planners ask

| Question | Answer | Used by |
|---|---|---|
| `place` | The units for each role of an application, with their addresses, folders and DNS answers | `RoleResolver`, `PlacementPolicy` |
| `check_rules` | The faults in the changes of a plan | Estate planner, before the first write |
| `trace` | Each translation, listener, route and network on the way to an address or a host name | Estate planner, bigip-report |
| `publish` | The outside addresses of an inside address, through all translations | DNS answers and GTM server addresses |
| `resolve` | The addresses of a host name, from the function of its DNS zone | `place`, `trace` |
| `architecture` | Devices, tiers, links, zones and networks to draw | bigip-report |

A placement also contains the facts that a plan must have:

| Part | Contents | Used by |
|---|---|---|
| `authorities` | Who writes each domain on each unit, and which members must confirm | The manifest of the orchestrator |
| `waves` | The units that can change at the same time. The far end is first, and DNS is last. | Stages of a release |
| `corrections` | Each address for which a function and a device gave different units | The program of the user |
| `unaddressed` | Each unit that has no address for the application | The program of the user |

The snapshot is the result of `InventorySource.snapshot` in the [planner extensions](planning.md#rules-and-planner-extensions). The estate says what is available. The [application](application-schema.md) says what it must have. A policy says what is permitted. The estate thus contains no application.

### How `place` selects units

The planner gives an application name, an ordered list of roles, and the addresses or host names of the application. For each role, the core does these steps:

1. Take the units that have the role.
2. Keep the units that a link reaches from the units of the earlier role.
3. Divide them by the `-per` label, such as `site`. For an address, keep the parts whose `route` contains it.
4. If the role selects by address and a device already has the address, only the unit of that device is possible.
5. Remove the units that do not have the free capacity. Put the units that already have the application first. They do not need the capacity again.
6. Sort the other units by the score from `-prefer`. If two scores are equal, sort by a digest of the application, the role and the unit.
7. If the role has a `-choose` function, use only the units that it returns, in its order.
8. Take `-count` units from each part. With `-spread rack`, take only one unit from each rack. If there is no count, take all of them.
9. Compare the units with each `limit`. With `-per chassis`, each chassis has its own limit. Without `-per`, all the devices of the limit share one.

The digest gives each application its own set of devices. One bad application then affects few others. If the user adds devices to a site, only a small part of the applications moves.

A planner can keep the units from the previous plan, and can exclude units. If there are not sufficient units, the answer gives the reason for each unit that was not possible:

```text
shop must have 2 units with the role app in east, and only 1 is possible: app-2: 400 mbps of 500
```

### Addresses

**One unit for each address.** With `role edge -by address -per site`, all ports of one address use the same unit in a site. The digest then contains the address and not the application. An address never moves to a different unit by accident: if its unit is full or excluded, the placement fails.

**Address on the device.** The user can keep the unit of each address in an IPAM. If a `-choose` function and a device disagree, the device is correct. The placement uses the unit of the device and adds a correction. The program of the user then corrects the IPAM.

**Address for each device.** In a cloud, each device has its own address for an application. The `-address` function returns it. If the function returns nothing, the placement puts the unit in `unaddressed`. The user then gets an address from the cloud provider.

**Reservation.** The program of the user reserves an address in its IPAM before it calls `place`. When the plan completes, the program sets the address to active. If the plan of a new application fails and rolls back, the program returns the address to the pool. The examples call this function `settle`. The library does not call an IPAM.

**Host names.** An application can give a host name in place of an address. The core then uses the function of the `dns-zone` and follows the translations to the address on the device.

### Traffic to an application

A `link -by host` selects the far end by the host name: the SNI of TLS, or the `Host` header of HTTP. Applications can then share an address. A role with `-tls pass` does not decrypt, so its units get no certificate and no HTTP profile.

With `link -same-address`, the far end has the same virtual server address as the near end. The near end sends the packet at layer 2 and does not change its addresses. The `-into` space is the VLAN between the two tiers. It separates the two uses of one address.

With `link -over virtual`, the two roles are on one device. The virtual server of the first role sends the connection to the second virtual server with the iRule command `virtual`. This link uses no network.

The estate has no route for a reply. BIG-IP returns it through the device that sent the request (auto last hop).

### DNS answers and drain

The placement gives each DNS unit its `answers`. An answer is the address that clients use. If a translation is between the clients and the device, the answer also contains the address on the device as its `translation`. GTM must have this address to find the state of the virtual server.

The administrator configures the translations on a firewall. The planner reads the `nat` items and never writes to the firewall.

`drain` names a site, a group or a device that must get no new clients. The placement keeps its units, so the configuration stays there:

| The address is | Effect of the drain |
|---|---|
| On more than one site, with `route -advertise address` | The units of that site do not advertise the address. BGP sends clients to a different site, and DNS does not change. |
| On one unit only | Its DNS answer has `enabled` set to false. DNS gives the address of a different unit. |

A drain that leaves no unit for the application is an error. It is also an error to drain one member of a pair, because the other member has the same addresses.

### How `trace` follows an address

```text
internet 203.0.113.10:443: east-public to 10.1.0.10:443 in corp
corp 10.1.0.10:443: /shop/www on east-edge-a
corp 10.1.8.20:8443: /shop/api on east-app-1
corp 10.1.16.5:8080: network east-servers
```

A flow can have a host name, and labels such as the site where the client arrives. It can also have a source address. The trace then shows each change to the source, so it shows the address that a server gets.

The listeners come from the configuration of the devices or from the definition. `publish` does the opposite: it starts with `10.1.0.10:443` in `corp` and returns `203.0.113.10:443` in `internet`. With two internet providers, it returns two addresses.

## Rules

A rule finds faults before the first write. The core has rules for all estates. The user adds rules as functions.

### Rules in the core

| Fault | Example of the message |
|---|---|
| An address is on two units in one part of a role that selects by address. | `198.51.100.10 is on edge-2 in fra, so edge-4 cannot have it` |
| The change is on a unit that the placement did not select. | `app-0007 is not in the placement of shop` |
| The role of the unit is static, observed or borrowed. | `a plan does not change egress-4, because the role egress is static` |
| The object is not in the folder of the role. | `/Common/http-xff is not in /acme, so portal cannot modify it` |
| The object uses an object that is not in the folder of the role or in `/Common`. | `/acme/portal uses /globex/tls, and only /acme and /Common are possible` |
| A pool member is not in the space of the role. | `/acme/portal has the member 10.2.0.9%2:8443, which is in globex and not in acme` |
| The object is in a `folder` that a different tool owns, or that is static. | `/Common/waf/base is in /Common/waf, which security owns` |

A customer of a service provider can thus use a shared object of `/Common`, but cannot change it.

An address without a route domain is in the space of the role. `%0` is always route domain 0, also in a partition that has a different default.

### Rules of the user

```python
def shared(change):
    common = [path for path in change.uses if path.startswith("/Common/")]
    return [f"{change.path} uses {path}" for path in common if path not in SHARED]


estate.add(Rule("common", change=shared))
```

| Option | It examines | When |
|---|---|---|
| `-device` | Each device | The program makes the snapshot |
| `-placement` | Each placement | `place` |
| `-change` | Each change to an object | `check_rules` |

A change contains the action, the unit, and the type and path of the object. It also contains the objects that it uses, its address and its pool members. The rule also gets the application, the role, the space and the folder. Each pool member contains its space and its smallest network. A rule can thus refuse a management address or a private address.

### The error

The names of the rule error record and its accessors below describe the design.
Use the [language manuals](../../bindings/README.md) for the error types and
fields available in an installed binding.

A rule returns a message for each fault. The library collects the messages of all rules and raises one error of the [taxonomy](errors.md#one-taxonomy): `InvalidError`, with the code `bigip.estate.rule-violated` and the structured field `violations`. Each violation has the rule ID, the message, the subject (an application, a unit or an object), the path and the origin in the source. The estate has no error type of its own.

| Language | Error | How to get the violations |
|---|---|---|
| Python, Ruby, TypeScript, Swift | `InvalidError` | `error.violations` |
| Java, Kotlin | `InvalidException` | `violations()` in Java, `violations` in Kotlin |
| Go | `*bigip.InvalidError` | `errors.As`, then `Violations` |
| Rust | `Error::Invalid` | `problem.violations()` |
| C++ | `bigip::invalid_error` | `violations()` |
| C | `bigip_error` | `bigip_error_violation_count` and `bigip_error_violation_message` |
| Tcl | `{BIGIP INVALID bigip.estate.rule-violated …}` | `violations` in the fields of `-errorcode` |

A function of the user can also raise its own exception. It stops the operation immediately and arrives at the caller without a change.

`Plan::for_placement` makes a plan on the units of a placement. It takes the authorities from the placement, so a manifest cannot send a change to a different device. It gives each change that it manages to `check`, and returns no plan if a rule finds a fault. The paths that an object uses come from its requirements and from its fields, such as `profiles`. A pool member that is a host name is an error, because a rule must have its address.

The user can also call `check_rules` directly, for example in a test of the rules. It can call functions of the user, so it is async in the async form. `check` stays the pure check of a draft.

## bigip-report

bigip-report reads the configuration of the devices and then uses the estate to connect them. It contains the Tcl interpreter, so a report can use the text or a Tcl program. A saved snapshot also works, so a Python or Go project can supply the estate for a report.

The report gives its observed devices, addresses and listeners to the snapshot. A `lookup identify` function connects an observed device to a device in the estate. If there is no function, the name, the identity or the file name must match.

The report asks for the `architecture`. A link in the drawing shows its source: the definition, the configuration or both. The report also shows a device that is only in the definition.
