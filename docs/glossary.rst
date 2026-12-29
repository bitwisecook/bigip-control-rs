Glossary
========

.. glossary::
   :sorted:

   ALPN
      Application-Layer Protocol Negotiation. The TLS extension that lets the
      server select an application protocol from the client's offer during
      the handshake.

   Authority
      The named system responsible for a set of objects. An object ID includes
      the authority so that two systems can each have an object with the same
      name.

   Backend
      The part of an operation that reads and applies changes to its target.
      A fixture backend keeps the target's objects in memory and can simulate
      failures. It does not connect to a BIG-IP.

   Wide IP
      A BIG-IP DNS configuration object for a domain name and record type.
      It specifies which pools to consider and how to select from them.

   Data group
      A named table of lookup records that iRules and other BIG-IP traffic
      policies can reference. An internal data group keeps its records in
      configuration. An external data group refers to a file object.

   DNS pool
      A group of targets for one DNS record type, with the settings that
      control how BIG-IP DNS chooses candidate answers.

   Time to live
      The number of seconds a resolver can retain a DNS record in its cache.
      The remaining TTL decreases while the record is cached.

   Negative caching
      A resolver stores a negative DNS result for later queries. For a name
      or record type that does not exist, the authority section's
      :term:`SOA` carries the cache time. See `RFC 2308, section 5
      <https://www.rfc-editor.org/rfc/rfc2308.html#section-5>`__.

   SOA
      Start of Authority. A DNS record with information about a zone.
      In a negative answer it also supplies the :term:`time to live <Time to live>` for
      that result.

   SVCB
      Service Binding. A DNS record type that can identify alternative
      endpoints and their connection parameters. See `RFC 9460, section 2
      <https://www.rfc-editor.org/rfc/rfc9460.html#section-2>`__.

   HTTPS record
      A :term:`SVCB`-compatible DNS record type for an HTTPS origin. It can
      give the client an alternative endpoint and parameters such as an
      application protocol or port. See `RFC 9460, section 9
      <https://www.rfc-editor.org/rfc/rfc9460.html#section-9>`__.

   PCP
      Port Control Protocol. A client uses it to request or manage a port
      mapping at an upstream device such as a NAT or firewall.
      See `RFC 6887, section 1 <https://www.rfc-editor.org/rfc/rfc6887.html#section-1>`__.

   MAP-T
      Mapping of Address and Port using Translation. It uses configured
      mapping rules to carry IPv4 traffic across an IPv6 network by
      translating packet headers. See `RFC 7599, section 5
      <https://www.rfc-editor.org/rfc/rfc7599.html#section-5>`__.

   Backend pool
      The group of servers that receives application traffic from a BIG-IP
      listener. In the example, these servers run the checkout application.

   Certificate and key chain entry
      One named certificate choice in a Client SSL profile. It links a
      certificate, a key and an optional certificate chain.

   Client SSL profile
      The BIG-IP profile for TLS between a client and a virtual server.
      It specifies which certificates the listener can present to clients.

   Server SSL profile
      The BIG-IP profile for TLS between BIG-IP and its upstream server.
      It can specify how BIG-IP authenticates that server.

   SNI
      Server Name Indication. The TLS ClientHello extension that carries
      the server name. A server typically uses it to select a certificate.

   MCP
      The BIG-IP daemon that processes configuration. The adaptor reports
      its phase. The configuration gate needs a running phase and a true
      configuration readiness flag.

   Baseline
      The set of observations used as the starting evidence for a preview or
      change. It may describe an actual read or the invented starting state
      of a fixture.

   Estate
      The named systems that work together to serve an application, together
      with their roles and dependencies. For example, an LTM system serves
      traffic and an authoritative DNS system publishes how to reach it.

   Fixture
      Test setup or data, in the usual programming sense. Here the checkout
      fixture is a JSON file with a manifest and starting observations. The
      framework's fixture backend is the in-memory test double that runs
      the deployment against that data.

   In doubt
      The journal records that a change might have taken effect, but the
      core cannot verify its outcome. Inspect or recover the same run before
      submitting a fresh change.

   Journal
      The store that records an admitted operation, its attempts and their
      outcomes. A durable journal lets another process reopen a run using
      its saved ID and the same authority configuration.

   Manifest
      The description of the desired estate. It says which systems and
      objects are involved, what should exist, and which objects depend on
      others.

   NetFlow
      A format for exporting records that describe network flows. A BIG-IP
      NetFlow profile configures the record version and sampling.

   Observation
      A record of what one read established about an object. It can say that
      the object was present, that it was absent, or that the read could not
      tell. A fixture can supply the same kind of record without a live read.
      The record does not refresh on its own.

      In Python, ``ABSENT`` is a definite absence without a recorded
      revision. ``VERSIONED_ABSENT``
      includes a revision. ``PRESENT`` records existence and ``UNKNOWN``
      records insufficient evidence.

   Preview
      A comparison of the desired configuration with the starting evidence.
      It reports proposed changes or blockers without applying them.

   Rehearsal
      A run of the deployment procedure against a fixture backend. This
      exercises applying changes, verifying them, and undoing them when
      necessary. Any simulated changes stay in memory.

   Request ID
      A caller-supplied identifier for one intended transaction. It ties
      repeated submission of that request to the same admitted run.

   Revision
      An identifier supplied by a source to distinguish versions of the
      object or its absence. It is not necessarily a date, time, or count.

   Rollback
      The work of undoing changes that were applied during an operation so
      that the target returns to its prior configuration. A rehearsal can
      show which changes were restored and which still need attention.

   Run
      An admitted operation recorded in the journal. Its handle or ID lets a
      caller inspect its status or wait for an outcome after leaving the
      original wait.

   ConfigSync
      BIG-IP configuration synchronisation between members of a device
      group. Use fresh observations from the expected peers to establish
      whether they have converged on the same configuration revision.

   SNAT
      Source network address translation. A BIG-IP feature that changes the
      source IP address of traffic sent towards a target. A configuration
      can select that address from a translation pool.

   Session persistence
      A BIG-IP policy that keeps related requests on the same backend when
      possible. A persistence profile defines the key, such as a cookie or
      source address.

   VLAN
      Virtual local area network. A logical network segment. A BIG-IP VLAN
      attaches interfaces or trunks to the segment and has tagging settings
      for those attachments.

   Traffic group
      A named set of BIG-IP traffic objects that share failover ownership.
      A floating traffic group can move between devices in a sync-failover
      group. Use a fresh operational observation to identify its current
      owner.

   Route map
      A routing policy with numbered entries. An entry can permit or deny a
      route and can include match conditions. A Declarative Onboarding route
      map associates its entries with a route domain.

   Routing prefix list
      A named list of numbered rules for matching IPv4 or IPv6 network
      prefixes. A rule has a permit or deny action and can specify a prefix
      length range. Route map conditions can refer to the list.

   BGP community
      A label carried with a BGP route. A routing policy can match the label
      to decide how to handle the route.

   Routing access list
      A routing policy object with numbered rules that contain actions and
      address conditions. A Declarative Onboarding routing access list can
      give each rule source and destination values and an exact-match flag.

   AS path
      The Border Gateway Protocol (BGP) path attribute that carries autonomous
      system numbers for a route. An AS-path filter contains pattern rules
      that can be referenced from a route map.

   BGP
      Border Gateway Protocol. A routing protocol used to exchange routes
      between peers. Its settings include an autonomous system number, a
      router identifier, and entries for families such as IPv4 and IPv6.

   Route redistribution
      A routing policy that selects routes from one routing source, such as
      static or connected routes, for use by a different routing protocol.
      A route map can limit which routes the policy selects.

   BGP graceful restart
      BGP settings that can allow participating peers to retain routes during
      a restart. The restart and stale-path timers define different parts of
      that behaviour. An operational observation shows actual peer state.

   BGP peer group
      A named BGP configuration that groups shared settings for neighbours.
      A Declarative Onboarding neighbour can name the group, whose address
      family settings can refer to inbound and outbound route maps.

   TCP
      Transmission Control Protocol. A transport protocol that delivers a
      reliable, ordered stream of bytes between endpoints.

   Nagle algorithm
      A TCP algorithm that holds some small sends while earlier sent data
      remains unacknowledged, so TCP can send more data together.

   LTM
      Local Traffic Manager. The BIG-IP module that manages how virtual servers
      accept and route traffic to backends. Its configuration includes
      listeners, pools, profiles and local traffic policies.

   OneConnect
      A BIG-IP profile for reusing server-side connections. It can configure
      separate limits such as maximum reuse count and maximum age.

   FastL4 profile
      A BIG-IP profile for Layer 4 traffic processing. It can contain flow
      timeouts and acceleration settings. Runtime evidence shows the
      processing used for an individual flow.

   HTTP compression
      Encoding of HTTP message content to reduce transfer size. A BIG-IP HTTP
      compression profile can supply a minimum size and gzip level.

   FastHTTP profile
      A BIG-IP profile for FastHTTP processing. Its configuration includes
      connection pool size and reuse settings.

   TIME-WAIT
      A TCP state after connection closure. It gives delayed segments time
      to expire before a later connection can use the same endpoint pair.

   WebSocket
      A protocol for sending messages in both directions over one connection.
      Its opening handshake can negotiate extensions such as compression.

   MX record
      Mail Exchange record. A DNS resource record that names a mail exchanger
      for a domain and gives its preference relative to other exchangers.

   SRV record
      Service record. A DNS resource record that names a host and port for a
      service and gives its priority and weight.

   NAPTR record
      Naming Authority Pointer record. A DNS resource record that carries a
      name rewrite rule for locating a service or other resource.

   GSLB
      Global server load balancing. BIG-IP DNS uses DNS responses to direct
      clients to services across sites. The configuration describes data
      centres, server objects, virtual servers and probe preferences.

   ICMP
      Internet Control Message Protocol. IP uses ICMP to carry control and
      error messages. An ICMP monitor can use request and reply messages to
      check address reachability.

   TLS
      Transport Layer Security. A protocol that can authenticate peers and
      protect application data in transit. HTTPS carries HTTP over TLS.

   Declarative Onboarding
      A BIG-IP engine for device setup. Its document describes requested
      device configuration and can include an outer DO envelope with target
      settings. The SDK can parse the document and project its native objects
      locally.

   Dry run
      A request to an engine to evaluate a proposed operation without applying
      the changes. A local parser exposes the requested dry-run flag.

   DNS synchronisation
      BIG-IP DNS settings that control configuration sharing in a named DNS
      synchronisation group. General settings include group name, tolerance,
      timeout and a zone-file synchronisation option. Use operational evidence
      to find the current state of the group.

   BIG-IP DNS server object
      A BIG-IP DNS configuration object that groups device addresses and the
      virtual servers available for DNS load balancing. The server object can
      name the data centre to which it belongs.

   DNS data centre
      A BIG-IP DNS configuration object that groups server objects by site
      and can supply probe preferences for those servers.

   DNS listener
      A BIG-IP configuration object that defines the address, port and
      transport for receiving DNS queries. Its profile and VLAN settings
      specify how to process queries and which network segments can use it.

   DNS profile
      A BIG-IP configuration object that defines the DNS processing
      features and actions for a listener that uses it.

   UDP
      User Datagram Protocol. A transport protocol that sends separate
      datagrams between endpoints without a connection.

   AS3 service address
      A Service_Address declaration object. It defines an address and
      address-level settings such as route advertisement. Several declared
      services can refer to the same address object.

   AS3 endpoint policy
      An Endpoint_Policy declaration object. A service can use it to specify
      a match strategy and an ordered set of rules, each with conditions
      and actions.

   DNS prober pool
      A BIG-IP DNS configuration object that lists servers eligible to
      perform probes and specifies how to select a member.

   Opaque field
      A field whose source value the model retains as raw evidence because
      it cannot interpret the value in that view. A typed getter can refuse
      to return a value for that field.

   iRule
      An event-driven Tcl program in BIG-IP configuration. A virtual server
      can refer to an ordered list of iRules to process its traffic.

   URI
      Uniform Resource Identifier. An identifier for a resource. An HTTP URI
      can contain a scheme, host, port, path and query.

   HTTP header
      A named field that carries information in an HTTP request or response.

   HTTP redirect
      An HTTP response that directs the client to a URI. The status code
      defines the redirect semantics and the Location field gives the URI.

   Persistence cookie
      An HTTP cookie that a load balancer can use to select a backend for
      related requests. It has a configured name and can have a lifetime.

   Source address persistence
      A persistence method that uses the client's source address to select a
      backend for related requests. A mask can group source addresses into
      a shared persistence key.

   Health monitor
      A configured test that BIG-IP uses to evaluate a target's health.
      Monitor settings can specify a protocol, message, timing and success
      criteria.

   Probe
      One attempt by a health monitor to test a target. A probe can send
      a request and check the response against the configured criteria.

   BFD
      Bidirectional Forwarding Detection. A protocol used to detect failure
      on the forwarding path between two network devices.

   ARP
      Address Resolution Protocol. It finds the link-layer address for an
      IPv4 address on a local network.

   Neighbour Discovery
      The IPv6 protocol that locates neighbours and routers on a local link.
      It can find the link-layer address for a neighbour's IPv6 address.

   Router advertisement
      An IPv6 message that a router sends on its local link. It can tell
      hosts about IPv6 prefixes and how long they are valid.

   NTP
      Network Time Protocol. A protocol used to synchronise device clocks
      with time sources on a network.

   HTTP CONNECT
      An HTTP method that asks a proxy to form a tunnel to a named host and port.

   SOCKS
      A protocol for sending connection requests through a proxy. The saved
      profile specifies the accepted protocol versions and default handling.

   DNS resolver
      A component that answers DNS queries by obtaining the requested
      records. A resolver can use configured forwarders for some names.

   DNS forwarding zone
      A configured DNS name and its subordinate names for which a resolver
      sends queries to selected nameservers.

   Failover
      Transfer of service ownership to another device that can continue to
      provide the service. A fresh observation identifies the current owner.

   Unicast
      Network delivery addressed to one receiver.

   Multicast
      Network delivery addressed to a group of receivers that join the
      selected group.

   Provisioning
      Configuration of a BIG-IP module's resource allocation and enablement
      level. A requested level does not report licence or service readiness.

   Blackhole route
      A route that discards traffic for the matching destination prefix.

   Address discovery
      Selection of addresses for a pool member. A declaration can supply
      fixed addresses or configure a lookup that the device performs.

   Fully qualified domain name
      A complete DNS name with all its parent labels. A trailing dot can
      show the DNS root explicitly.

   AAAA record
      A DNS record that gives an IPv6 address for a name.

   External monitor
      A health monitor that uses a program stored as a device file to test
      a target.

   CA certificate
      A certificate that gives the identity and public key of a certificate
      authority. Software uses trusted CA certificates to verify certificate
      chains.

   Syslog
      A standard format and protocol for log messages. A sender can forward
      messages to a remote receiver.

   Syslog facility
      The category in a syslog message that identifies its source or use.

   Log publisher
      A configuration object that specifies where selected log messages go.
      A log filter can name a publisher by reference.

   Trunk
      A device configuration object that groups physical interfaces into
      one logical link.

   LACP
      Link Aggregation Control Protocol. Connected devices use it to agree
      which physical links can operate together as an aggregate.

   VLAN group
      A BIG-IP configuration object that groups VLANs in one logical
      attachment and specifies how traffic is bridged between them.

   Path MTU discovery
      A network process that determines the largest packet size that can
      travel along a path. A BIG-IP tunnel can have a setting that controls
      whether it uses Path MTU discovery.

   Tunnel
      A logical interface that carries traffic by encapsulating it for
      transport between endpoints.

   VXLAN
      Virtual Extensible LAN. An overlay that carries Ethernet frames over
      IP in UDP packets.

   GENEVE
      Generic Network Virtualization Encapsulation. An overlay protocol that
      carries traffic over UDP with an extensible header.

   GRE
      Generic Routing Encapsulation. A protocol that carries a packet or
      frame inside another network packet.

   IP-in-IP
      Encapsulation of an IP packet inside another IP packet.

   DS-Lite
      Dual-Stack Lite. A method for carrying IPv4 traffic over an IPv6 network.

   Singleton
      A kind represented by a single native object in its scope. A
      device-wide singleton can use an empty object path.

   Log rotation
      Replacement of an active log file with a new one, with separate rules
      that govern how many older files to keep.

   Software image
      A file that packages software for installation.

   Boot volume
      A named storage volume that can hold an installed software build and
      supply a system boot.

   Connection mirroring
      Copying selected connection state to a peer. This lets that peer
      continue the mirrored connections after failover.

   Automatic failback
      Automatic transfer of service back to its preferred device when it
      becomes eligible again.

   MAC masquerade
      Use of a configured MAC address that can move with a floating traffic
      group during failover.

   Network address list
      A named BIG-IP network configuration object for address entries. A
      declaration can use the list as a source selector in a firewall rule.

   Network port list
      A named BIG-IP network configuration object for port entries. A
      declaration can include individual ports and ranges in the list.

   Firewall policy
      A named group of traffic rules with match conditions and actions.
      A policy attachment determines where the rules are evaluated.

   Management IP firewall
      The rule collection for traffic addressed to a BIG-IP device's
      management IP address.

   State transition
      A change from one state to another. In the pool rehearsal, creating the
      simulated pool changes its state from absent to present. If a later
      step fails, rollback removes the pool and it becomes absent again.

   Adaptor
      The layer that binds one authority's drivers to the object model. It
      loads observations, qualifies proposed changes and translates execution
      units into native operations.

   Admission
      The point at which execution records and accepts a checked request. An
      admitted run can outlive the caller's wait.

   Catalogue
      The definitions of BIG-IP object kinds, fields, links and supported
      operations used to project a native reply or prepare a native change.
      Support can depend on the BIG-IP build and driver.

   Draft
      A mutable description of intended changes. A draft can use a view as
      starting evidence and add, edit or remove desired objects in memory.

   Device handle
      The SDK object that selects one named :term:`Authority` on an
      :term:`Adaptor`. Use the handle to read observations or draft changes
      through the authority's driver. Selecting the handle does no I/O.

   Driver
      The component an :term:`Adaptor` uses to read or change one authority.
      A native driver implements one protocol or format, such as iControl
      REST, tmsh or an archive. A composed driver can use several drivers.

   Composed driver
      One :term:`Driver` that selects between child drivers for the same
      authority. Its rule specifies when a child can provide an answer or
      carry a change. The adaptor sees one driver for that authority.

   Configuration cache
      A driver wrapper that retains eligible configuration reads for a
      limited time. A read can use it when the operation permits a retained
      answer. A fresh read, qualification, write readback and recovery
      bypass the cache.

   Fence
      An execution check that protects a change against a competing or stale
      claim. A fence is scoped to the operation and its protected resource.

   Folder
      A namespace at or below a partition that can contain objects and other
      folders. The full object path records the folder hierarchy.

   Object ID
      The identity used for an object across an estate. The authority,
      catalogue kind and native name identify the object. Use the qualified
      path when the object is named within a partition.

   Object path
      The qualified path of a named object within one authority. For example,
      /Common/checkout starts in the Common partition.

   Partition
      An administrative namespace on BIG-IP. The first segment of a qualified
      object path names its partition.

   Qualification
      A check of whether a proposed operation can proceed with the selected
      authority, account, driver, supported operations and evidence. A failed
      check identifies a blocker before the corresponding operation runs.

   Recovery
      Work to find or resolve the outcome of an existing run. Recovery uses
      its saved identity and the available evidence, including any unresolved
      attempt, before considering another submission.

   Transport
      The component that carries a driver's request or provides a source of
      bytes. It owns transport concerns such as peer trust, deadlines and
      bounds.

   View
      The observations returned by a load, exposed as values, typed objects
      and links. Reading properties on an existing view does not refresh it.
      Load again for newer evidence.

   Activation
      A step that changes which objects serve traffic. A verified activation
      depends on readiness and readback for the serving path.

   Archive
      A saved BIG-IP configuration or diagnostic package. SCF contains
      configuration text. UCS and QKView carry files and can include
      different scope and detail.

   Attempt
      One execution of an admitted unit. The journal stores its identity,
      unit and receipt so recovery can find its result.

   Capability
      Evidence that an authority and driver support a particular operation
      under the required conditions. A qualified route can depend on the BIG-
      IP build and account.

   Carrier
      The concrete way a driver request reaches its source. For example, tmsh
      can use SSH or shell over REST.

   Claim
      A recorded right to manage or modify a resource scope under the
      applicable owner or execution rule. Read the claim with its scope.

   Commit point
      The step where an operation can make its intended effect visible. A
      prepared operation can hold committed prerequisites before its switch.

   Compensation
      A checked action that restores an earlier verified state after a later
      step fails.

   Declaration
      Structured input for a particular configuration engine, such as AS3. A
      parse reads the declaration. Applying it uses a separate operation.

   Delivery
      What the transport knows about a request reaching its target. The
      recorded values are not-sent, maybe-delivered and answered.

   Dependency
      An object, placement or verified operation that another step requires
      before it can continue.

   Drift
      A difference between current observations and the previously recorded
      configuration or expected state.

   Finding
      A typed check result attached to a location in a declarative document.
      A finding can report a missing or invalid field.

   Inverse
      The checked operation that reverses a particular forward change. It
      uses evidence about what the change did and the earlier state.

   Kind
      The catalogue's identifier for an object type, such as ltm/pool. A key
      combines kind with its name and any required parent.

   Observation coverage
      The objects, fields and relationships for which a read supplies
      evidence. An omitted item outside that scope can remain unknown.

   Ownership
      The recorded responsibility for a resource or selected fields. An
      object can exist without belonging to the current deployment.

   Outbox
      The part of the execution store that records authorised work for later
      delivery. A relay reads and delivers its committed records.

   Placement
      The association between an application resource and the authority or
      site where it belongs. Inventory and policy constrain the selection.

   Prepared run
      An admitted run whose prerequisite units at a preparation boundary have
      completed. The run can hold locks while it waits for the switch
      decision.

   Provenance
      Evidence of a value's source, scope and read. Use it to decide which
      configuration assertions the value supports.

   Receipt
      The record that associates a native operation or its readback with an
      attempt. A receipt can contain a native task or transaction identity.

   Release
      The desired move from one application revision to another. Its plan
      orders the affected sites and their traffic allocations.

   Serving path
      The devices and objects that let a client reach an application. Check
      the dependencies from publication and ingress to the backend.

   Stage
      An ordered portion of a release with its own prerequisites, desired
      allocation and verification criteria.

   Switch
      The unit at a preparation boundary that makes the intended activation
      or configuration change. Execute it only after the required decision.

   Unit
      One native operation or bounded group of steps the executor can admit,
      track and verify.

   Destination
      The address and port for a connection. A BIG-IP destination can include
      a route domain.

   Network prefix
      The initial bits of an IP address that identify a network. The number
      after the slash gives the count of these bits.

   Route domain
      A BIG-IP routing namespace. For example, ``%7`` specifies route
      domain 7. An explicit ``%0`` specifies route domain 0. An address
      without a route domain can use the default of its partition.


   Transaction
      The request to apply changes under one checked execution scope.
      The transaction keeps the desired changes and their starting evidence.
      Admission records a run for that request.

   Cancellation
      A request to stop waiting or to stop work at a safe point, depending on
      the method. After admission, use the recorded run to find the outcome.

   Synchronous call
      A call that returns its result before the caller can continue. A local
      accessor can be synchronous without contacting the device.

   Asynchronous call
      A call whose result the caller can wait for separately. The binding
      documents which operations can run while the caller waits, and which
      cancellations affect the run.

   SCTP
      Stream Control Transmission Protocol. It carries messages in an
      association. An endpoint can have multiple network addresses.

   IP time to live
      The IPv4 header field that limits how far a packet can travel. A
      forwarding device decreases the field before it sends the packet.
      The IPv6 Hop Limit field serves the same purpose.
