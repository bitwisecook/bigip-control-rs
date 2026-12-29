# Estate examples in each language

These examples describe the estate definition design. They specify placement
callbacks, rules and the saved text format. Some examples include interfaces
that the installed bindings do not expose.

For runnable examples, start with the [language manuals](../../bindings/README.md).
Use the [checkout walkthrough](checkout-workload.md#rehearse-and-interpret-results)
to see the current planner's inputs, publication order and rollback result.
Swift and Kotlin have checkout planning guides. Use a binding with an estate
executor for the grouped rehearsal.

[Estate definition](estate-definition.md) · [Estates and releases](planning.md) · [Native types](native-types.md)

[The text](#the-text) · [Python](#python) · [Ruby](#ruby) · [TypeScript and JavaScript](#typescript-and-javascript) · [Rust](#rust) · [Go](#go) · [Java](#java) · [Kotlin](#kotlin) · [Swift](#swift) · [C++](#c) · [C](#c-1) · [Tcl](#tcl)

Each language has the same five examples:

1. **A definition with functions.** The functions find the address of a device, the addresses of a host name, and both directions of a translation. `place` then starts from a host name.
2. **Functions for placement.** They select a T1 pair, the T2 devices that are ready, the number of devices and the order of the devices.
3. **Rules.** `shared` is for a service provider. `servers` and `exits` are for a large estate.
4. **The error.** A service provider compares three changes with its rules and gets all the faults in one native error.
5. **Save and load.** This part is optional. The user decides where the text goes, and gives the functions back.

The tables in the examples are data of the user. A real project can read them from a file, an IPAM, a CMDB or a cloud API. The examples leave out small helper functions of the user, such as `ha_pair`, which returns two devices and their group.

| Language | Function in place of a value | Fixed argument | Write the text | Read the text |
|---|---|---|---|---|
| Python | `address=management` | `partial(ring, "stable")` | `estate.dumps()` | `Estate.loads(text, functions=[…])` |
| Ruby | `address: method(:management)` | `BigIP.call(method(:ring), "stable")` | `estate.dump` | `Estate.load(text, functions: […])` |
| TypeScript | `address: management` | `call(ring, "stable")` | `estate.toText()` | `Estate.parse(text, { functions })` |
| Rust | `.address(Call::named("management"))` | `.with(["stable"])` | `estate.to_text()` | `Estate::from_text(&text, &functions)` |
| Go | `AddressFrom: management` | `ring.With("stable")` | `estate.MarshalText()` | `estate.Parse(text, management, …)` |
| Java | `.address(MANAGEMENT)` | `RING.with("stable")` | `estate.toText()` | `Estate.parse(text, MANAGEMENT, …)` |
| Kotlin | `addressFrom = ::management` | `::ring with "stable"` | `estate.toText()` | `Estate.parse(text, ::management, …)` |
| Swift | `address: .from(management)` | `ring.with("stable")` | `estate.text()` | `Estate(text:functions:)` |
| C++ | `.address(management)` | `ring.with({"stable"})` | `estate.to_text()` | `Estate::parse(text, {management, …})` |
| C | `.address_from = &management` | `.where_arguments = BIGIP_NAMES("stable")` | `bigip_estate_write` | `bigip_estate_read` |
| Tcl | `-address-from management` | `-where {ring stable}` | `bigip::estate::text` | `bigip::estate::read` |

If a placement has no unit for a role, each language gives an empty list for that role.

## Trace the same placement in each binding

Each binding supplies data and placement callbacks to the estate definition. The core applies the rules. Start with the Python fixture to see how authorities and [desired objects](../glossary.rst#term-Manifest) reach the planner.

<a id="estate-languages-flow-diagram"></a>

<!-- diagram: linked plan-flow -->

![Desired resources enter the estate planner. Qualify the preview before admitting checked execution.](../guides/plan-flow.svg)

[Try the checkout estate](../../bindings/python/docs/estate-deployment.md) · [Review the Python definitions](estate-languages.md#python) · [Diagram source](../guides/plan-flow.dot)

<a id="estate-languages-worked-example"></a>

Run the fixture with the Python binding installed. It reports `create` for a versioned absence and `blocked` for unknown evidence.

```bash
python bindings/python/examples/estate/observed_object.py
```

## The text

The design specifies one text format for the same definition in each language. This is the text of the first example.

```tcl
estate lookups
space internet
space dmz
device fw -kind firewall
device lb-a -space dmz -address-from management
device lb-b -space dmz -address-from management
group lb -members {lb-a lb-b} -sync automatic
dns-zone example -space internet -records resolve
nat firewall -at fw -outside-space internet -inside-space dmz -translate inward -publish outward
```

This is the text of the service provider in the fourth example. Each customer has a route domain, a folder and two VLANs:

```tcl
estate msp
space internet
device fw -kind firewall
device shared-a
device shared-b
group shared -members {shared-a shared-b} -sync automatic
rule common -change shared
space acme -route-domain 1
role acme -devices shared -folder /acme -space acme
space globex -route-domain 2
role globex -devices shared -folder /globex -space globex
network 10.1.0.0/28 -name acme-outside -space acme -vlan 1001
network 10.2.0.0/24 -name acme-inside -space acme -vlan 2001
network 10.1.0.0/28 -name globex-outside -space globex -vlan 1002
network 10.2.0.0/24 -name globex-inside -space globex -vlan 2002
nat portal.acme.example -at fw -outside 198.51.100.5 -inside 10.1.0.5 -outside-space internet -inside-space acme
nat portal.globex.example -at fw -outside 198.51.100.21 -inside 10.1.0.5 -outside-space internet -inside-space globex
```

The functions and rules for placement are for an estate with four tiers and two sorts of site. These are the lines that use them:

```tcl
role t0 -devices gtm -configures gtm
role t1 -labels {tier t1} -by address -count 1 -per site -choose pair -tls pass
role t2 -labels {tier t2} -where {ring stable} -count-from size -per site -spread rack -prefer headroom
role pop-t1 -labels {tier pop} -count 2 -per site -prefer free -address elastic -tls pass
role pop-t2 -labels {tier pop}
role t3 -labels {tier t3} -management static
link t0 t1 -carries dns
link t1 t2 -within site -by host -into handoff -same-address
link t2 t3 -within egress
link t0 pop-t1 -carries dns
link pop-t1 pop-t2 -by host -over virtual
link pop-t2 t3 -within egress
route 198.51.100.0/24 -via t1 -space internet -within {anycast a} -source bgp -advertise address
route 203.0.113.0/24 -via t1 -space internet -within {anycast b} -source bgp -advertise address
limit one-site -on t1 -per anycast -amounts {changes 1}
limit four-t2 -on t2 -per site -amounts {changes 4}
limit one-device -on pop-t1 -per site -amounts {changes 1}
rule servers -change servers
rule exits -placement exits
```

## Python

A function is an ordinary function. `functools.partial` gives it fixed arguments.

**A definition with functions**

```python
MANAGEMENT = {"lb-a": "192.0.2.11", "lb-b": "192.0.2.12"}  # from the CMDB
INSIDE = {"203.0.113.10": "10.0.0.10"}  # from the firewall
OUTSIDE = {inside: outside for outside, inside in INSIDE.items()}


def management(device):
    return MANAGEMENT[device.name]


def resolve(host):
    return {answer[4][0] for answer in getaddrinfo(host, None, AF_INET)}


def inward(flow):
    return INSIDE.get(str(flow.destination.address))


def outward(endpoint):
    return OUTSIDE.get(str(endpoint.address))


def lookups():
    return Estate("lookups", [
        Space("internet"), Space("dmz"), Device("fw", kind="firewall"),
        *ha_pair("lb", space="dmz", address=management),
        DnsZone("example", space="internet", records=resolve),
        Nat("firewall", at="fw", outside_space="internet", inside_space="dmz", translate=inward, publish=outward),
    ])


def place_by_name():
    shop = lookups().snapshot().place("shop", "lb", host="shop.example")
    return shop["lb"][0].addresses  # DNS gives 203.0.113.10, and the firewall changes it to 10.0.0.10
```

**Functions for placement**

```python
PAIRS = {("fra", ip_address("198.51.100.10")): "fra-t1-2"}  # from NetBox
RINGS = {"fra-t2-0007": "early"}  # from ServiceNow
SIZES = {"shop": 8, "search": 40}
BUSY = {"fra-t2-0011": 85}


def pair(part):
    name = PAIRS.get((part.part, part.address))
    return name and [name]


def ring(name, device):
    return RINGS.get(device.name, "stable") == name


def size(part):
    return SIZES.get(part.application, 4)


def headroom(unit):
    return 100 - BUSY.get(unit.name, 0)
```

**Rules**

```python
SHARED = {"/Common/tls-modern", "/Common/http-xff"}
CLOSED = [ip_network(net) for net in ("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "100.64.0.0/10")]


def shared(change):
    """A customer can use these objects of /Common, and no others."""
    common = [path for path in change.uses if path.startswith("/Common/")]
    return [f"{change.path} uses {path}" for path in common if path not in SHARED]


def servers(change):
    """The servers are on the internet, so a pool has no RFC 1918 address and no management address."""
    found = [member.address for member in change.members if any(member.address in net for net in CLOSED)]
    return [f"{change.path} has the member {address}" for address in found]


def exits(placement):
    """If one T3 pair fails, an anycast site must have another."""
    pairs = Counter(unit.labels["site"] for unit in placement["t3"] if "anycast" in unit.labels)
    return [f"{site} has only one T3 pair" for site, count in pairs.items() if count == 1]
```

**The error**

```python
def check_portal():
    snapshot = msp().snapshot()
    portal = snapshot.place("portal", "acme", address="10.1.0.5")
    changes = [
        Change("create", "shared", "ltm/pool", "/acme/portal", members=["10.2.0.9%1:8443", "10.2.0.9%2:8443"]),
        Change("create", "shared", "ltm/virtual", "/acme/portal", uses=["/Common/tls-modern", "/Common/tls-old"]),
        Change("modify", "shared", "ltm/profile/http", "/Common/http-xff"),
    ]
    try:
        snapshot.check_rules(portal, changes)  # a plan does this before it writes
    except bigip.InvalidError as error:     # code bigip.estate.rule-violated
        return [violation.message for violation in error.violations]
```

**Save and load**

```python
def save(estate, path):
    path.write_text(estate.dumps())


def load(path):
    return Estate.loads(path.read_text(), functions=[pair, ring, size, headroom, free, elastic, servers, exits])
```

## Ruby

A function is a `Method`. `BigIP.call` gives it fixed arguments.

**A definition with functions**

```ruby
MANAGEMENT = { "lb-a" => "192.0.2.11", "lb-b" => "192.0.2.12" }.freeze # from the CMDB
INSIDE = { "203.0.113.10" => "10.0.0.10" }.freeze # from the firewall

def management(device)
  MANAGEMENT.fetch(device.name)
end

def resolve(host)
  Addrinfo.getaddrinfo(host, nil, :INET, :STREAM).map(&:ip_address)
end

def inward(flow)
  INSIDE[flow.destination.address.to_s]
end

def outward(endpoint)
  INSIDE.key(endpoint.address.to_s)
end

def lookups
  Estate.new("lookups", [
    Space.new("internet"), Space.new("dmz"), Device.new("fw", kind: "firewall"),
    *ha_pair("lb", space: "dmz", address: method(:management)),
    DnsZone.new("example", space: "internet", records: method(:resolve)),
    Nat.new("firewall", at: "fw", outside_space: "internet", inside_space: "dmz",
                        translate: method(:inward), publish: method(:outward))
  ])
end

def place_by_name
  shop = lookups.snapshot.place("shop", "lb", host: "shop.example")
  shop["lb"].first.addresses # DNS gives 203.0.113.10, and the firewall changes it to 10.0.0.10
end
```

**Functions for placement**

```ruby
PAIRS = { ["fra", IPAddr.new("198.51.100.10")] => "fra-t1-2" }.freeze # from NetBox
RINGS = { "fra-t2-0007" => "early" }.freeze # from ServiceNow
SIZES = { "shop" => 8, "search" => 40 }.freeze
BUSY = { "fra-t2-0011" => 85 }.freeze

def pair(part)
  name = PAIRS[[part.part, part.address]]
  name && [name]
end

def ring(name, device)
  RINGS.fetch(device.name, "stable") == name
end

def size(part)
  SIZES.fetch(part.application, 4)
end

def headroom(unit)
  100 - BUSY.fetch(unit.name, 0)
end
```

**Rules**

```ruby
SHARED = %w[/Common/tls-modern /Common/http-xff].freeze
CLOSED = %w[10.0.0.0/8 172.16.0.0/12 192.168.0.0/16 100.64.0.0/10].map { |net| IPAddr.new(net) }.freeze

# A customer can use these objects of /Common, and no others.
def shared(change)
  common = change.uses.select { |path| path.start_with?("/Common/") }
  (common - SHARED).map { |path| "#{change.path} uses #{path}" }
end

# The servers are on the internet, so a pool has no RFC 1918 address and no management address.
def servers(change)
  found = change.members.select { |member| CLOSED.any? { |net| net.include?(member.address) } }
  found.map { |member| "#{change.path} has the member #{member.address}" }
end

# If one T3 pair fails, an anycast site must have another.
def exits(placement)
  units = placement["t3"].select { |unit| unit.labels.key?("anycast") }
  pairs = units.group_by { |unit| unit.labels["site"] }
  pairs.select { |_, all| all.one? }.map { |site, _| "#{site} has only one T3 pair" }
end
```

**The error**

```ruby
def check_portal
  snapshot = msp.snapshot
  portal = snapshot.place("portal", "acme", address: "10.1.0.5")
  changes = [
    Change.new("create", "shared", "ltm/pool", "/acme/portal", members: %w[10.2.0.9%1:8443 10.2.0.9%2:8443]),
    Change.new("create", "shared", "ltm/virtual", "/acme/portal", uses: %w[/Common/tls-modern /Common/tls-old]),
    Change.new("modify", "shared", "ltm/profile/http", "/Common/http-xff")
  ]
  snapshot.check_rules(portal, changes) # a plan does this before it writes
rescue BigIP::InvalidError => error
  error.violations.map(&:message)
end
```

**Save and load**

```ruby
def save(estate, path)
  File.write(path, estate.dump)
end

def load_estate(path)
  functions = %i[pair ring size headroom free elastic servers exits].map { |name| method(name) }
  Estate.load(File.read(path), functions: functions)
end
```

## TypeScript and JavaScript

A function can be asynchronous. `call` gives it fixed arguments. The snapshot closes at the end of its scope.

**A definition with functions**

```ts
const managementOf = new Map([["lb-a", "192.0.2.11"], ["lb-b", "192.0.2.12"]]); // from the CMDB
const insideOf = new Map([["203.0.113.10", "10.0.0.10"]]); // from the firewall
const outsideOf = new Map([...insideOf].map(([outside, inside]) => [inside, outside]));

export const management = (device: Device) => managementOf.get(device.name);
export const resolve = async (host: string) =>
  (await lookup(host, { all: true, family: 4 })).map(({ address }) => address);
export const inward = (flow: Flow) => insideOf.get(flow.destination.address);
export const outward = (endpoint: Endpoint) => outsideOf.get(endpoint.address);

export const lookups = () => new Estate("lookups", [
  new Space("internet"), new Space("dmz"), new Device("fw", { kind: "firewall" }),
  ...haPair("lb", { space: "dmz", address: management }),
  new DnsZone("example", { space: "internet", records: resolve }),
  new Nat("firewall", {
    at: "fw", outsideSpace: "internet", insideSpace: "dmz", translate: inward, publish: outward,
  }),
]);

export async function placeByName() {
  await using snapshot = await lookups().snapshot();
  const shop = await snapshot.place("shop", ["lb"], { host: "shop.example" });
  return shop.lb[0].addresses; // DNS gives 203.0.113.10, and the firewall changes it to 10.0.0.10
}
```

**Functions for placement**

```ts
const pairs = new Map([["fra 198.51.100.10", "fra-t1-2"]]); // from NetBox
const rings = new Map([["fra-t2-0007", "early"]]); // from ServiceNow
const sizes = new Map([["shop", 8], ["search", 40]]);
const busy = new Map([["fra-t2-0011", 85]]);

async function pair(part: Part) {
  const name = pairs.get(`${part.part} ${part.address}`);
  return name ? [name] : undefined;
}

const ring = (name: string, device: Device) => (rings.get(device.name) ?? "stable") === name;
const size = (part: Part) => sizes.get(part.application) ?? 4;
const headroom = (unit: Unit) => 100 - (busy.get(unit.name) ?? 0);
```

**Rules**

```ts
const sharedObjects = new Set(["/Common/tls-modern", "/Common/http-xff"]);
const closed = new BlockList();
closed.addSubnet("10.0.0.0", 8);
closed.addSubnet("172.16.0.0", 12);
closed.addSubnet("192.168.0.0", 16);
closed.addSubnet("100.64.0.0", 10);

/** A customer can use these objects of /Common, and no others. */
export const shared = ({ path, uses }: Change) => uses
  .filter(used => used.startsWith("/Common/") && !sharedObjects.has(used)).map(used => `${path} uses ${used}`);

/** The servers are on the internet, so a pool has no RFC 1918 address and no management address. */
export const servers = ({ path, members }: Change) => members
  .filter(member => closed.check(member.address)).map(member => `${path} has the member ${member.address}`);

/** If one T3 pair fails, an anycast site must have another. */
export function exits({ t3 = [] }: Placement) {
  const pairs = Map.groupBy(t3.filter(unit => unit.labels.anycast), unit => unit.labels.site);
  return [...pairs].filter(([, units]) => units.length === 1).map(([site]) => `${site} has only one T3 pair`);
}
```

**The error**

```ts
export async function checkPortal() {
  await using snapshot = await (await msp()).snapshot();
  const portal = await snapshot.place("portal", ["acme"], { address: "10.1.0.5" });
  const changes = [
    new Change("create", "shared", "ltm/pool", "/acme/portal", {
      members: ["10.2.0.9%1:8443", "10.2.0.9%2:8443"],
    }),
    new Change("create", "shared", "ltm/virtual", "/acme/portal", {
      uses: ["/Common/tls-modern", "/Common/tls-old"],
    }),
    new Change("modify", "shared", "ltm/profile/http", "/Common/http-xff"),
  ];
  try {
    await snapshot.checkRules(portal, changes); // a plan does this before it writes
  } catch (error) {
    if (error instanceof InvalidError) return error.violations.map(violation => violation.message);
    throw error;
  }
}
```

**Save and load**

```ts
export const save = (estate: Estate, path: string) => writeFile(path, estate.toText());

export const load = async (path: string) =>
  Estate.parse(await readFile(path, "utf8"), {
    functions: [pair, ring, size, headroom, free, elastic, servers, exits],
  });
```

## Rust

`Call::named` puts the name in the definition, and `Functions` contains the code. Each function gets its fixed arguments first.

**A definition with functions**

```rust
const MANAGEMENT: [(&str, &str); 2] = [("lb-a", "192.0.2.11"), ("lb-b", "192.0.2.12")]; // from the CMDB
const INSIDE: [([u8; 4], [u8; 4]); 1] = [([203, 0, 113, 10], [10, 0, 0, 10])]; // from the firewall

pub fn management(_: &[String], device: Device) -> Option<&'static str> {
    MANAGEMENT.iter().find(|(name, _)| *name == device.name).map(|(_, address)| *address)
}

pub fn resolve(_: &[String], host: String) -> Vec<IpAddr> {
    let found = (host.as_str(), 0).to_socket_addrs().into_iter().flatten();
    found.map(|address| address.ip()).filter(IpAddr::is_ipv4).collect()
}

pub fn inward(_: &[String], flow: Flow) -> Option<IpAddr> {
    let address = flow.destination.address;
    INSIDE.iter().find(|(outside, _)| address == IpAddr::from(*outside)).map(|(_, inside)| (*inside).into())
}

pub fn outward(_: &[String], endpoint: Endpoint) -> Option<IpAddr> {
    INSIDE.iter().find(|(_, inside)| endpoint.address == IpAddr::from(*inside)).map(|(outside, _)| (*outside).into())
}

pub fn lookups() -> Result<Estate> {
    let mut estate = Estate::new("lookups");
    estate.extend(["internet", "dmz"].map(Space::new));
    estate.add(Device::new("fw").kind("firewall"));
    let member = |device: Device| device.space("dmz").address(Call::named("management"));
    estate.extend(ha_pair("lb", SyncMode::Automatic, member));
    estate.add(DnsZone::new("example").space("internet").records(Call::named("resolve")));
    let nat = Nat::new("firewall").at("fw").outside_space("internet").inside_space("dmz");
    estate.add(nat.translate(Call::named("inward")).publish(Call::named("outward")));
    estate.bind(&functions());
    Ok(estate)
}

pub fn place_by_name() -> Result<Vec<IpAddr>> {
    let demand = Demand::new("shop", ["lb"]).hosts(["shop.example"]);
    let shop = lookups()?.snapshot([])?.place(&demand)?;
    Ok(shop.roles["lb"][0].addresses.clone()) // DNS gives 203.0.113.10, and the firewall changes it to 10.0.0.10
}
```

**Functions for placement**

```rust
fn pair(_: &[String], part: Part) -> Option<[&'static str; 1]> {
    match (part.part?.as_str(), part.address?.to_string().as_str()) {
        ("fra", "198.51.100.10") => Some(["fra-t1-2"]), // from NetBox
        _ => None,
    }
}

fn ring(arguments: &[String], device: Device) -> bool {
    let ring = if device.name == "fra-t2-0007" { "early" } else { "stable" }; // from ServiceNow
    arguments == [ring]
}

fn size(_: &[String], part: Part) -> usize {
    match part.application.as_str() {
        "shop" => 8,
        "search" => 40,
        _ => 4,
    }
}

fn headroom(_: &[String], unit: Unit) -> u32 {
    if unit.name == "fra-t2-0011" { 15 } else { 100 }
}
```

**Rules**

```rust
const SHARED: [&str; 2] = ["/Common/tls-modern", "/Common/http-xff"];
const CLOSED: [&str; 4] = ["10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "100.64.0.0/10"];

/// A customer can use these objects of `/Common`, and no others.
pub fn shared(_: &[String], change: Change) -> Vec<String> {
    let common = change.uses.iter().filter(|path| path.starts_with("/Common/"));
    let other = common.filter(|path| !SHARED.contains(&path.as_str()));
    other.map(|path| format!("{} uses {path}", change.path)).collect()
}

/// The servers are on the internet, so a pool has no RFC 1918 address and no management address.
pub fn servers(_: &[String], change: Change) -> Vec<String> {
    let closed: Vec<IpNet> = CLOSED.iter().filter_map(|net| net.parse().ok()).collect();
    let addresses = change.members.iter().map(|member| member.address);
    let found = addresses.filter(|address| closed.iter().any(|net| net.contains(address)));
    found.map(|address| format!("{} has the member {address}", change.path)).collect()
}

/// If one T3 pair fails, an anycast site must have another.
pub fn exits(_: &[String], placement: Placement) -> Vec<String> {
    let mut pairs = BTreeMap::new();
    for unit in placement.roles.get("t3").into_iter().flatten().filter(|unit| unit.labels.contains_key("anycast")) {
        *pairs.entry(&unit.labels["site"]).or_insert(0) += 1;
    }
    let alone = pairs.into_iter().filter(|(_, count)| *count == 1);
    alone.map(|(site, _)| format!("{site} has only one T3 pair")).collect()
}
```

**The error**

```rust
pub fn check_portal() -> Result<Vec<String>> {
    let snapshot = msp()?.snapshot([])?;
    let portal = snapshot.place(&Demand::new("portal", ["acme"]).addresses(["10.1.0.5".parse()?]))?;
    let members = ["10.2.0.9%1:8443".parse()?, "10.2.0.9%2:8443".parse()?];
    let changes = [
        Change::new(Action::Create, "shared", "ltm/pool", "/acme/portal").members(members),
        Change::new(Action::Create, "shared", "ltm/virtual", "/acme/portal")
            .uses(["/Common/tls-modern", "/Common/tls-old"]),
        Change::new(Action::Modify, "shared", "ltm/profile/http", "/Common/http-xff"),
    ];
    match snapshot.check_rules(&portal, &changes) { // a plan does this before it writes
        Ok(()) => Ok(Vec::new()),
        Err(bigip_control::Error::Invalid(problem)) if problem.code() == "bigip.estate.rule-violated" => {
            Ok(problem.violations().iter().map(|violation| violation.message).collect())
        }
        Err(error) => Err(error.into()),
    }
}
```

**Save and load**

```rust
fn functions() -> Functions {
    Functions::new()
        .with("pair", pair)
        .with("ring", ring)
        .with("size", size)
        .with("headroom", headroom)
        .with("free", free)
        .with("elastic", elastic)
        .with("management", management)
        .with("resolve", resolve)
        .with("inward", inward)
        .with("outward", outward)
        .with("shared", shared)
        .with("servers", servers)
        .with("exits", exits)
}

pub fn save(estate: &Estate, path: &Path) -> Result<()> {
    Ok(fs::write(path, estate.to_text()?)?)
}

pub fn load(path: &Path) -> Result<Estate> {
    Ok(Estate::from_text(&fs::read_to_string(path)?, &functions())?)
}
```

## Go

A function gets a `context.Context`, and returns a value and an error. `estate.Func` gives it a name.

**A definition with functions**

```go
var (
	managements = map[string]string{"lb-a": "192.0.2.11", "lb-b": "192.0.2.12"} // from the CMDB
	insides     = map[netip.Addr]netip.Addr{                                    // from the firewall
		netip.MustParseAddr("203.0.113.10"): netip.MustParseAddr("10.0.0.10"),
	}
)

var (
	management = estate.Func("management", func(_ context.Context, device estate.Device) (string, error) {
		return managements[device.Name], nil
	})
	resolve = estate.Func("resolve", func(ctx context.Context, host string) ([]netip.Addr, error) {
		return net.DefaultResolver.LookupNetIP(ctx, "ip4", host)
	})
	inward = estate.Func("inward", func(_ context.Context, flow estate.Flow) (netip.Addr, error) {
		return insides[flow.Destination.Addr()], nil
	})
	outward = estate.Func("outward", func(_ context.Context, endpoint netip.AddrPort) ([]netip.Addr, error) {
		var found []netip.Addr
		for outside, inside := range insides {
			if inside == endpoint.Addr() {
				found = append(found, outside)
			}
		}
		return found, nil
	})
)

func lookups() *estate.Estate {
	definition := estate.New("lookups",
		estate.Space{Name: "internet"}, estate.Space{Name: "dmz"}, estate.Device{Name: "fw", Kind: "firewall"})
	definition.Add(haPair("lb", "automatic", estate.Device{Space: "dmz", AddressFrom: management})...)
	definition.Add(
		estate.DNSZone{Name: "example", Space: "internet", Records: resolve},
		estate.Nat{Name: "firewall", At: "fw", OutsideSpace: "internet", InsideSpace: "dmz",
			Translate: inward, Publish: outward},
	)
	return definition
}

func placeByName(ctx context.Context) ([]netip.Addr, error) {
	shop, err := place(ctx, lookups(), estate.Demand{
		Application: "shop", Roles: []string{"lb"}, Hosts: []string{"shop.example"},
	})
	if err != nil {
		return nil, err
	}
	return shop.Roles["lb"][0].Addresses, nil // DNS gives 203.0.113.10, and the firewall changes it to 10.0.0.10
}
```

**Functions for placement**

```go
type at struct {
	part    string
	address netip.Addr
}

var (
	pairs = map[at]string{{"fra", netip.MustParseAddr("198.51.100.10")}: "fra-t1-2"} // from NetBox
	rings = map[string]string{"fra-t2-0007": "early"}                                // from ServiceNow
	sizes = map[string]int{"shop": 8, "search": 40}
	busy  = map[string]int{"fra-t2-0011": 85}
)

var (
	pair = estate.Func("pair", func(_ context.Context, part estate.Part) ([]string, error) {
		name, found := pairs[at{part.Part, part.Address}]
		if !found {
			return nil, nil
		}
		return []string{name}, nil
	})
	ring = estate.FuncWith("ring", func(_ context.Context, names []string, device estate.Device) (bool, error) {
		return cmp.Or(rings[device.Name], "stable") == names[0], nil
	})
	size = estate.Func("size", func(_ context.Context, part estate.Part) (int, error) {
		return cmp.Or(sizes[part.Application], 4), nil
	})
	headroom = estate.Func("headroom", func(_ context.Context, unit estate.Unit) (int, error) {
		return 100 - busy[unit.Name], nil
	})
)
```

**Rules**

```go
var (
	sharedObjects = []string{"/Common/tls-modern", "/Common/http-xff"}
	closed        = []netip.Prefix{
		netip.MustParsePrefix("10.0.0.0/8"), netip.MustParsePrefix("172.16.0.0/12"),
		netip.MustParsePrefix("192.168.0.0/16"), netip.MustParsePrefix("100.64.0.0/10"),
	}
)

var (
	// A customer can use these objects of /Common, and no others.
	shared = estate.Func("shared", func(_ context.Context, change estate.Change) (faults []string, err error) {
		for _, path := range change.Uses {
			if strings.HasPrefix(path, "/Common/") && !slices.Contains(sharedObjects, path) {
				faults = append(faults, change.Path+" uses "+path)
			}
		}
		return faults, nil
	})
	// The servers are on the internet, so a pool has no RFC 1918 address and no management address.
	servers = estate.Func("servers", func(_ context.Context, change estate.Change) (faults []string, err error) {
		for _, member := range change.Members {
			if slices.ContainsFunc(closed, func(net netip.Prefix) bool { return net.Contains(member.Addr()) }) {
				faults = append(faults, fmt.Sprintf("%s has the member %s", change.Path, member.Addr()))
			}
		}
		return faults, nil
	})
	// If one T3 pair fails, an anycast site must have another.
	exits = estate.Func("exits", func(_ context.Context, placement *estate.Placement) (faults []string, err error) {
		pairs := map[string]int{}
		for _, unit := range placement.Roles["t3"] {
			if unit.Labels["anycast"] != "" {
				pairs[unit.Labels["site"]]++
			}
		}
		for site, count := range pairs {
			if count == 1 {
				faults = append(faults, site+" has only one T3 pair")
			}
		}
		return faults, nil
	})
)
```

**The error**

```go
func checkPortal(ctx context.Context) ([]string, error) {
	definition, err := msp(ctx)
	if err != nil {
		return nil, err
	}
	snapshot, err := definition.Snapshot(ctx)
	if err != nil {
		return nil, err
	}
	portal, err := snapshot.Place(ctx, estate.Demand{
		Application: "portal", Roles: []string{"acme"}, Addresses: []netip.Addr{netip.MustParseAddr("10.1.0.5")},
	})
	if err != nil {
		return nil, err
	}
	err = snapshot.CheckRules(ctx, portal, // a plan does this before it writes
		estate.Change{Action: "create", Unit: "shared", Kind: "ltm/pool", Path: "/acme/portal",
			Members: estate.Members("10.2.0.9%1:8443", "10.2.0.9%2:8443")},
		estate.Change{Action: "create", Unit: "shared", Kind: "ltm/virtual", Path: "/acme/portal",
			Uses: []string{"/Common/tls-modern", "/Common/tls-old"}},
		estate.Change{Action: "modify", Unit: "shared", Kind: "ltm/profile/http", Path: "/Common/http-xff"},
	)
	var refused *bigip.InvalidError
	if !errors.As(err, &refused) {
		return nil, err
	}
	var messages []string
	for _, violation := range refused.Violations {
		messages = append(messages, violation.Message)
	}
	return messages, nil
}
```

**Save and load**

```go
func save(definition *estate.Estate, path string) error {
	text, err := definition.MarshalText()
	if err != nil {
		return err
	}
	return os.WriteFile(path, text, 0o600)
}

func load(path string) (*estate.Estate, error) {
	text, err := os.ReadFile(path)
	if err != nil {
		return nil, err
	}
	return estate.Parse(text, pair, ring, size, headroom, free, elastic, servers, exits)
}
```

## Java

A function is a `Call`. Its functional interface can throw an exception.

**A definition with functions**

```java
static final Map<String, String> ADDRESSES_OF = Map.of("lb-a", "192.0.2.11", "lb-b", "192.0.2.12"); // CMDB
static final Map<String, String> INSIDE = Map.of("203.0.113.10", "10.0.0.10"); // from the firewall

static final Call<Device, String> MANAGEMENT = Call.of("management", device -> ADDRESSES_OF.get(device.name()));
static final Call<String, List<String>> RESOLVE = Call.of("resolve",
    host -> Stream.of(InetAddress.getAllByName(host)).filter(Inet4Address.class::isInstance)
        .map(InetAddress::getHostAddress).toList());
static final Call<Flow, String> INWARD = Call.of("inward", flow -> INSIDE.get(flow.destination().address()));
static final Call<Endpoint, List<String>> OUTWARD = Call.of("outward", endpoint -> INSIDE.entrySet().stream()
    .filter(nat -> nat.getValue().equals(endpoint.address())).map(Map.Entry::getKey).toList());

static Estate lookups() {
    return new Estate("lookups")
        .add(new Space("internet"), new Space("dmz"), new Device("fw").kind("firewall"))
        .addAll(haPair("lb", "automatic", device -> device.space("dmz").address(MANAGEMENT)))
        .add(new DnsZone("example").space("internet").records(RESOLVE),
            new Nat("firewall").at("fw").outsideSpace("internet").insideSpace("dmz")
                .translate(INWARD).publish(OUTWARD));
}

static List<String> placeByName() {
    var shop = lookups().snapshot().place(Demand.of("shop", "lb").hosts("shop.example"));
    // DNS gives 203.0.113.10, and the firewall changes it to 10.0.0.10.
    return shop.role("lb").getFirst().addresses();
}
```

**Functions for placement**

```java
static final Map<List<String>, String> PAIRS = Map.of(List.of("fra", "198.51.100.10"), "fra-t1-2"); // from NetBox
static final Map<String, String> RINGS = Map.of("fra-t2-0007", "early"); // from ServiceNow
static final Map<String, Integer> SIZES = Map.of("shop", 8, "search", 40);
static final Map<String, Integer> BUSY = Map.of("fra-t2-0011", 85);

static final Call<Part, List<String>> PAIR = Call.of("pair", part -> {
    var name = PAIRS.get(List.of(part.part(), part.address()));
    return name == null ? null : List.of(name);
});
static final Call<Device, Boolean> RING = Call.of("ring",
    (arguments, device) -> RINGS.getOrDefault(device.name(), "stable").equals(arguments.getFirst()));
static final Call<Part, Integer> SIZE = Call.of("size", part -> SIZES.getOrDefault(part.application(), 4));
static final Call<Unit, Integer> HEADROOM = Call.of("headroom", unit -> 100 - BUSY.getOrDefault(unit.name(), 0));
```

**Rules**

```java
static final Set<String> SHARED_OBJECTS = Set.of("/Common/tls-modern", "/Common/http-xff");
static final List<String> CLOSED = List.of("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "100.64.0.0/10");

/** A customer can use these objects of /Common, and no others. */
static final Call<Change, List<String>> SHARED = Call.of("shared", change -> change.uses().stream()
    .filter(path -> path.startsWith("/Common/") && !SHARED_OBJECTS.contains(path))
    .map(path -> change.path() + " uses " + path).toList());

/** The servers are on the internet, so a pool has no RFC 1918 address and no management address. */
static final Call<Change, List<String>> SERVERS = Call.of("servers", change -> change.members().stream()
    .filter(member -> CLOSED.stream().anyMatch(member::isWithin))
    .map(member -> change.path() + " has the member " + member.address()).toList());

/** If one T3 pair fails, an anycast site must have another. */
static final Call<Placement, List<String>> EXITS = Call.of("exits", placement -> placement.role("t3").stream()
    .filter(unit -> unit.labels().containsKey("anycast"))
    .collect(Collectors.groupingBy(unit -> unit.labels().get("site"))).entrySet().stream()
    .filter(site -> site.getValue().size() == 1).map(site -> site.getKey() + " has only one T3 pair").toList());
```

**The error**

```java
static List<String> checkPortal() throws IOException, InterruptedException {
    var snapshot = msp().snapshot();
    var portal = snapshot.place(Demand.of("portal", "acme").addresses("10.1.0.5"));
    try {
        snapshot.checkRules(portal, // a plan does this before it writes
            new Change("create", "shared", "ltm/pool", "/acme/portal")
                .members("10.2.0.9%1:8443", "10.2.0.9%2:8443"),
            new Change("create", "shared", "ltm/virtual", "/acme/portal")
                .uses("/Common/tls-modern", "/Common/tls-old"),
            new Change("modify", "shared", "ltm/profile/http", "/Common/http-xff"));
        return List.of();
    } catch (InvalidException error) {
        return error.violations().stream().map(Violation::message).toList();
    }
}
```

**Save and load**

```java
static void save(Estate estate, Path path) throws IOException {
    Files.writeString(path, estate.toText());
}

static Estate load(Path path) throws IOException {
    return Estate.parse(Files.readString(path), PAIR, RING, SIZE, HEADROOM, FREE, ELASTIC, SERVERS, EXITS);
}
```

## Kotlin

The definition is a builder block. A function is a function reference.

**A definition with functions**

```kotlin
val managements = mapOf("lb-a" to "192.0.2.11", "lb-b" to "192.0.2.12") // from the CMDB
val insides = mapOf("203.0.113.10" to "10.0.0.10") // from the firewall

fun management(device: Device) = managements[device.name]
fun resolve(host: String) = InetAddress.getAllByName(host).filterIsInstance<Inet4Address>().map { it.hostAddress }
fun inward(flow: Flow) = insides[flow.destination.address]
fun outward(endpoint: Endpoint) = insides.filterValues { it == endpoint.address }.keys.toList()

fun lookups() = estate("lookups") {
    space("internet", "dmz")
    device("fw", kind = "firewall")
    val members = listOf("lb-a", "lb-b").map { device(it, space = "dmz", addressFrom = ::management) }
    group("lb", members, sync = "automatic")
    dnsZone("example", space = "internet", records = ::resolve)
    nat("firewall", at = "fw", outsideSpace = "internet", insideSpace = "dmz",
        translate = ::inward, publish = ::outward)
}

fun placeByName(): List<String> {
    val shop = lookups().snapshot().place(Demand("shop", listOf("lb"), hosts = listOf("shop.example")))
    return shop["lb"].first().addresses // DNS gives 203.0.113.10, and the firewall changes it to 10.0.0.10
}
```

**Functions for placement**

```kotlin
val pairs = mapOf(("fra" to "198.51.100.10") to "fra-t1-2") // from NetBox
val rings = mapOf("fra-t2-0007" to "early") // from ServiceNow
val sizes = mapOf("shop" to 8, "search" to 40)
val busy = mapOf("fra-t2-0011" to 85)

fun pair(part: Part) = pairs[part.part to part.address]?.let { listOf(it) }
fun ring(name: String, device: Device) = rings.getOrDefault(device.name, "stable") == name
fun size(part: Part) = sizes[part.application] ?: 4
fun headroom(unit: Unit) = 100 - (busy[unit.name] ?: 0)
```

**Rules**

```kotlin
val sharedObjects = setOf("/Common/tls-modern", "/Common/http-xff")
val closed = listOf("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "100.64.0.0/10")

/** A customer can use these objects of /Common, and no others. */
fun shared(change: Change) = change.uses.filter { it.startsWith("/Common/") && it !in sharedObjects }
    .map { "${change.path} uses $it" }

/** The servers are on the internet, so a pool has no RFC 1918 address and no management address. */
fun servers(change: Change) = change.members.filter { member -> closed.any(member::isWithin) }
    .map { "${change.path} has the member ${it.address}" }

/** If one T3 pair fails, an anycast site must have another. */
fun exits(placement: Placement) = placement["t3"].filter { "anycast" in it.labels }
    .groupBy { it.labels["site"] }.filterValues { it.size == 1 }.keys.map { "$it has only one T3 pair" }
```

**The error**

```kotlin
fun checkPortal(): List<String> {
    val snapshot = msp().snapshot()
    val portal = snapshot.place(Demand("portal", listOf("acme"), addresses = listOf("10.1.0.5")))
    val changes = listOf(
        Change("create", "shared", "ltm/pool", "/acme/portal",
            members = listOf("10.2.0.9%1:8443", "10.2.0.9%2:8443")),
        Change("create", "shared", "ltm/virtual", "/acme/portal",
            uses = listOf("/Common/tls-modern", "/Common/tls-old")),
        Change("modify", "shared", "ltm/profile/http", "/Common/http-xff"),
    )
    return try {
        snapshot.checkRules(portal, changes) // a plan does this before it writes
        emptyList()
    } catch (error: InvalidException) {
        error.violations.map { it.message }
    }
}
```

**Save and load**

```kotlin
fun save(estate: Estate, file: File) = file.writeText(estate.toText())

fun load(file: File) = Estate.parse(file.readText(),
    ::pair, ::ring, ::size, ::headroom, ::free, ::elastic, ::servers, ::exits)
```

## Swift

The definition is a result builder. A function is a `Call`, and can be asynchronous.

**A definition with functions**

```swift
let managements = ["lb-a": "192.0.2.11", "lb-b": "192.0.2.12"]  // from the CMDB
let insides = ["203.0.113.10": "10.0.0.10"]  // from the firewall

let management = Call<Device, String?>("management") { device in managements[device.name] }
let resolve = Call<String, [String]>("resolve") { host in Host(name: host).addresses.filter { $0.contains(".") } }
let inward = Call<Flow, String?>("inward") { flow in insides[flow.destination.address] }
let outward = Call<Endpoint, [String]>("outward") { endpoint in
    insides.filter { $0.value == endpoint.address }.map(\.key)
}

func lookups() -> Estate {
    Estate("lookups") {
        Space("internet")
        Space("dmz")
        Device("fw", kind: "firewall")
        Device("lb-a", space: "dmz", address: .from(management))
        Device("lb-b", space: "dmz", address: .from(management))
        Group("lb", members: ["lb-a", "lb-b"], sync: .automatic)
        DNSZone("example", space: "internet", records: resolve)
        Nat("firewall", at: "fw", outsideSpace: "internet", insideSpace: "dmz", translate: inward, publish: outward)
    }
}

func placeByName() async throws -> [String] {
    let shop = try await lookups().snapshot().place(Demand("shop", on: ["lb"], hosts: ["shop.example"]))
    return shop["lb"][0].addresses  // DNS gives 203.0.113.10, and the firewall changes it to 10.0.0.10
}
```

**Functions for placement**

```swift
let pairs = ["fra 198.51.100.10": "fra-t1-2"]  // from NetBox
let rings = ["fra-t2-0007": "early"]  // from ServiceNow
let sizes = ["shop": 8, "search": 40]
let busy = ["fra-t2-0011": 85]

let pair = Call<Part, [String]?>("pair") { part in
    guard let site = part.part, let address = part.address else { return nil }
    return pairs["\(site) \(address)"].map { [$0] }
}
let ring = Call<Device, Bool>("ring") { arguments, device in rings[device.name, default: "stable"] == arguments[0] }
let size = Call<Part, Int>("size") { part in sizes[part.application, default: 4] }
let headroom = Call<Unit, Int>("headroom") { unit in 100 - busy[unit.name, default: 0] }
```

**Rules**

```swift
let sharedObjects: Set = ["/Common/tls-modern", "/Common/http-xff"]
let closed = ["10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "100.64.0.0/10"]

/// A customer can use these objects of /Common, and no others.
let shared = Call<Change, [String]>("shared") { change in
    change.uses.filter { $0.hasPrefix("/Common/") && !sharedObjects.contains($0) }.map { "\(change.path) uses \($0)" }
}

/// The servers are on the internet, so a pool has no RFC 1918 address and no management address.
let servers = Call<Change, [String]>("servers") { change in
    change.members.filter { member in closed.contains { member.isWithin($0) } }
        .map { "\(change.path) has the member \($0.address)" }
}

/// If one T3 pair fails, an anycast site must have another.
let exits = Call<Placement, [String]>("exits") { placement in
    let units = placement["t3"].filter { $0.labels["anycast"] != nil }
    let pairs = Dictionary(grouping: units) { $0.labels["site", default: ""] }
    return pairs.filter { $0.value.count == 1 }.map { "\($0.key) has only one T3 pair" }
}
```

**The error**

```swift
func checkPortal() async throws -> [String] {
    let snapshot = try await msp().snapshot()
    let portal = try await snapshot.place(Demand("portal", on: ["acme"], addresses: ["10.1.0.5"]))
    let changes = [
        Change(.create, unit: "shared", kind: "ltm/pool", path: "/acme/portal",
               members: ["10.2.0.9%1:8443", "10.2.0.9%2:8443"]),
        Change(.create, unit: "shared", kind: "ltm/virtual", path: "/acme/portal",
               uses: ["/Common/tls-modern", "/Common/tls-old"]),
        Change(.modify, unit: "shared", kind: "ltm/profile/http", path: "/Common/http-xff"),
    ]
    do {
        try await snapshot.checkRules(portal, changes)  // a plan does this before it writes
        return []
    } catch let error as InvalidError {
        return error.violations.map(\.message)
    }
}
```

**Save and load**

```swift
func save(_ estate: Estate, to url: URL) throws {
    try estate.text().write(to: url, atomically: true, encoding: .utf8)
}

func load(from url: URL) throws -> Estate {
    try Estate(text: String(contentsOf: url, encoding: .utf8),
               functions: [pair, ring, size, headroom, free, elastic, servers, exits])
}
```

## C++

A function is a `Call` with a name and a lambda.

**A definition with functions**

```cpp
const std::map<std::string, std::string> managements{{"lb-a", "192.0.2.11"}, {"lb-b", "192.0.2.12"}};  // CMDB
const std::map<std::string, std::string> insides{{"203.0.113.10", "10.0.0.10"}};  // from the firewall

std::optional<std::string> find(const std::map<std::string, std::string> &table, const std::string &key) {
    const auto found = table.find(key);
    return found == table.end() ? std::nullopt : std::optional(found->second);
}

const Call<std::optional<std::string>(Device)> management{
    "management", [](auto &, const Device &device) { return find(managements, device.name); }};
const Call<Names(std::string)> resolve{"resolve", [](auto &, const std::string &host) {
    addrinfo wanted{}, *all = nullptr;
    wanted.ai_family = AF_INET;
    wanted.ai_socktype = SOCK_STREAM;
    const int code = getaddrinfo(host.c_str(), nullptr, &wanted, &all);
    if (code) throw std::runtime_error(gai_strerror(code));
    const std::unique_ptr<addrinfo, decltype(&freeaddrinfo)> owner(all, freeaddrinfo);
    Names addresses;
    for (const auto *one = all; one; one = one->ai_next) {
        char text[INET_ADDRSTRLEN];
        inet_ntop(AF_INET, &reinterpret_cast<const sockaddr_in *>(one->ai_addr)->sin_addr, text, sizeof text);
        addresses.emplace_back(text);
    }
    return addresses;
}};
const Call<std::optional<std::string>(Flow)> inward{
    "inward", [](auto &, const Flow &flow) { return find(insides, flow.destination.address); }};
const Call<Names(Endpoint)> outward{"outward", [](auto &, const Endpoint &endpoint) {
    Names found;
    for (const auto &[outside, inside] : insides) {
        if (inside == endpoint.address) found.push_back(outside);
    }
    return found;
}};

Estate lookups() {
    Estate estate("lookups");
    estate.add(Space("internet"), Space("dmz"), Device("fw").kind("firewall"));
    estate.add(ha_pair("lb", "automatic", [](Device &device) { device.space("dmz").address(management); }));
    return estate.add(DnsZone("example").space("internet").records(resolve),
                      Nat("firewall").at("fw").outside_space("internet").inside_space("dmz")
                          .translate(inward).publish(outward));
}

Names place_by_name() {
    const auto shop = lookups().snapshot().place(
        {.application = "shop", .roles = {"lb"}, .hosts = {"shop.example"}});
    return shop.role("lb").front().addresses;  // DNS gives 203.0.113.10, and the firewall changes it to 10.0.0.10
}
```

**Functions for placement**

```cpp
const std::map<std::string, std::string> pairs{{"fra 198.51.100.10", "fra-t1-2"}};  // from NetBox
const std::map<std::string, std::string> rings{{"fra-t2-0007", "early"}};  // from ServiceNow
const std::map<std::string, int> sizes{{"shop", 8}, {"search", 40}};
const std::map<std::string, int> busy{{"fra-t2-0011", 85}};

const Call<std::optional<Names>(Part)> pair{"pair", [](auto &, const Part &part) -> std::optional<Names> {
    const auto name = find(pairs, part.part + " " + part.address);
    return name ? std::optional(Names{*name}) : std::nullopt;
}};
const Call<bool(Device)> ring{"ring", [](const Arguments &arguments, const Device &device) {
    return find(rings, device.name).value_or("stable") == arguments.at(0);
}};
const Call<int(Part)> size{"size", [](auto &, const Part &part) {
    return sizes.contains(part.application) ? sizes.at(part.application) : 4;
}};
const Call<int(Unit)> headroom{"headroom", [](auto &, const Unit &unit) {
    return busy.contains(unit.name) ? 100 - busy.at(unit.name) : 100;
}};
```

**Rules**

```cpp
const Names shared_objects{"/Common/tls-modern", "/Common/http-xff"};
const Names closed{"10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "100.64.0.0/10"};

// A customer can use these objects of /Common, and no others.
const Call<Names(Change)> shared{"shared", [](auto &, const Change &change) {
    Names faults;
    for (const auto &path : change.uses) {
        const bool listed = std::ranges::find(shared_objects, path) != shared_objects.end();
        if (path.starts_with("/Common/") && !listed) faults.push_back(change.path + " uses " + path);
    }
    return faults;
}};

// The servers are on the internet, so a pool has no RFC 1918 address and no management address.
const Call<Names(Change)> servers{"servers", [](auto &, const Change &change) {
    Names faults;
    for (const auto &member : change.members) {
        const auto within = [&](auto &prefix) { return member.is_within(prefix); };
        if (std::ranges::any_of(closed, within)) faults.push_back(change.path + " has the member " + member.address);
    }
    return faults;
}};

// If one T3 pair fails, an anycast site must have another.
const Call<Names(Placement)> exits{"exits", [](auto &, const Placement &placement) {
    std::map<std::string, int> pairs;
    for (const auto &unit : placement.role("t3")) {
        if (unit.labels.contains("anycast")) ++pairs[unit.labels.at("site")];
    }
    Names faults;
    for (const auto &[site, count] : pairs) {
        if (count == 1) faults.push_back(site + " has only one T3 pair");
    }
    return faults;
}};
```

**The error**

```cpp
Names check_portal() {
    const auto snapshot = msp().snapshot();
    const auto portal = snapshot.place({.application = "portal", .roles = {"acme"}, .addresses = {"10.1.0.5"}});
    const std::vector<Change> changes{
        {.action = "create", .unit = "shared", .kind = "ltm/pool", .path = "/acme/portal",
         .members = {"10.2.0.9%1:8443", "10.2.0.9%2:8443"}},
        {.action = "create", .unit = "shared", .kind = "ltm/virtual", .path = "/acme/portal",
         .uses = {"/Common/tls-modern", "/Common/tls-old"}},
        {.action = "modify", .unit = "shared", .kind = "ltm/profile/http", .path = "/Common/http-xff"},
    };
    Names messages;
    try {
        snapshot.check_rules(portal, changes);  // a plan does this before it writes
    } catch (const bigip::invalid_error &error) {
        for (const auto &violation : error.violations) messages.push_back(violation.message);
    }
    return messages;
}
```

**Save and load**

```cpp
void save(const Estate &estate, const std::filesystem::path &path) {
    std::ofstream(path) << estate.to_text();
}

Estate load(const std::filesystem::path &path) {
    std::ifstream file(path);
    const std::string text{std::istreambuf_iterator<char>(file), {}};
    return Estate::parse(text, {::pair, ring, ::size, headroom, free_addresses, elastic, servers, exits});
}
```

## C

A function gets a `bigip_question` and fills a `bigip_answer`. The question has a typed pointer for each sort of input. A pointer that does not apply is `NULL`.

**A definition with functions**

```c
// The device addresses are from the CMDB, and the NAT is from the firewall.
static const bigip_label managements[] = {{"lb-a", "192.0.2.11"}, {"lb-b", "192.0.2.12"}, {0}};
static const bigip_label insides[] = {{"203.0.113.10", "10.0.0.10"}, {0}};

static void find_management(void *context, const bigip_question *question, bigip_answer *answer) {
    (void)context;
    const char *address = bigip_label_value(managements, question->device->name);
    if (address) bigip_answer_text(answer, "%s", address);
}

static void find_host(void *context, const bigip_question *question, bigip_answer *answer) {
    (void)context;
    const struct addrinfo wanted = {.ai_family = AF_INET, .ai_socktype = SOCK_STREAM};
    struct addrinfo *all = NULL;
    const int code = getaddrinfo(question->host, NULL, &wanted, &all);
    if (code) bigip_answer_fail(answer, "%s: %s", question->host, gai_strerror(code));
    for (const struct addrinfo *one = all; one; one = one->ai_next) {
        char address[INET_ADDRSTRLEN];
        inet_ntop(AF_INET, &((const struct sockaddr_in *)one->ai_addr)->sin_addr, address, sizeof address);
        bigip_answer_text(answer, "%s", address);
    }
    if (all) freeaddrinfo(all);
}

static void find_inside(void *context, const bigip_question *question, bigip_answer *answer) {
    (void)context;
    const char *inside = bigip_label_value(insides, question->flow->destination.address);
    if (inside) bigip_answer_text(answer, "%s", inside);
}

static void find_outside(void *context, const bigip_question *question, bigip_answer *answer) {
    (void)context;
    for (bigip_labels nat = insides; nat->name; nat++) {
        if (strcmp(nat->value, question->endpoint->address) == 0) bigip_answer_text(answer, "%s", nat->name);
    }
}

static const bigip_function management = {.name = "management", .ask = find_management};
static const bigip_function resolve = {.name = "resolve", .ask = find_host};
static const bigip_function inward = {.name = "inward", .ask = find_inside};
static const bigip_function outward = {.name = "outward", .ask = find_outside};

bigip_estate *lookups(void) {
    bigip_estate *estate = bigip_estate_new("lookups");
    bigip_add(estate, space, .name = "internet");
    bigip_add(estate, space, .name = "dmz");
    bigip_add(estate, device, .name = "fw", .kind = "firewall");
    ha_pair(estate, "lb", "automatic", (bigip_device){.space = "dmz", .address_from = &management});
    bigip_add(estate, dns_zone, .name = "example", .space = "internet", .records = &resolve);
    bigip_add(estate, nat, .name = "firewall", .at = "fw", .outside_space = "internet", .inside_space = "dmz",
              .translate = &inward, .publish = &outward);
    return estate;
}

// DNS gives 203.0.113.10, and the firewall changes it to 10.0.0.10.
bigip_placement *place_by_name(bigip_error **error) {
    return place(lookups(), &(bigip_demand){.application = "shop", .roles = BIGIP_NAMES("lb"),
                                            .hosts = BIGIP_NAMES("shop.example")}, error);
}
```

**Functions for placement**

```c
static void find_pair(void *context, const bigip_question *question, bigip_answer *answer) {
    (void)context;  // from NetBox
    const bigip_part *part = question->part;
    if (strcmp(part->part, "fra") == 0 && strcmp(part->address, "198.51.100.10") == 0) {
        bigip_answer_text(answer, "fra-t1-2");
    }
}

static void is_in_ring(void *context, const bigip_question *question, bigip_answer *answer) {
    (void)context;  // from ServiceNow
    const char *ring = strcmp(question->device->name, "fra-t2-0007") == 0 ? "early" : "stable";
    bigip_answer_bool(answer, strcmp(ring, question->arguments[0]) == 0);
}

static void find_size(void *context, const bigip_question *question, bigip_answer *answer) {
    (void)context;
    const char *application = question->part->application;
    bigip_answer_number(answer, strcmp(application, "shop") == 0 ? 8 : strcmp(application, "search") == 0 ? 40 : 4);
}

static void find_headroom(void *context, const bigip_question *question, bigip_answer *answer) {
    (void)context;
    bigip_answer_number(answer, strcmp(question->unit->name, "fra-t2-0011") == 0 ? 15 : 100);
}

static const bigip_function pair = {.name = "pair", .ask = find_pair};
static const bigip_function ring = {.name = "ring", .ask = is_in_ring};
static const bigip_function size = {.name = "size", .ask = find_size};
static const bigip_function headroom = {.name = "headroom", .ask = find_headroom};
```

**Rules**

```c
static bool is_listed(bigip_names names, const char *name) {
    while (*names && strcmp(*names, name) != 0) names++;
    return *names != NULL;
}

// A customer can use these objects of /Common, and no others.
static void check_shared(void *context, const bigip_question *question, bigip_answer *answer) {
    (void)context;
    const bigip_names listed = BIGIP_NAMES("/Common/tls-modern", "/Common/http-xff");
    for (bigip_names path = question->change->uses; *path; path++) {
        if (strncmp(*path, "/Common/", 8) != 0 || is_listed(listed, *path)) continue;
        bigip_answer_text(answer, "%s uses %s", question->change->path, *path);
    }
}

// The servers are on the internet, so a pool has no RFC 1918 address and no management address.
static void check_servers(void *context, const bigip_question *question, bigip_answer *answer) {
    (void)context;
    const bigip_names closed = BIGIP_NAMES("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "100.64.0.0/10");
    for (const bigip_member *member = question->change->members; member->endpoint; member++) {
        if (!bigip_address_within(member->address, closed)) continue;
        bigip_answer_text(answer, "%s has the member %s", question->change->path, member->address);
    }
}

// If one T3 pair fails, an anycast site must have another.
static void check_exits(void *context, const bigip_question *question, bigip_answer *answer) {
    (void)context;
    size_t count;
    const bigip_unit *units = bigip_placement_units(question->placement, "t3", &count);
    for (size_t index = 0; index < count; index++) {
        const char *site = bigip_label_value(units[index].labels, "site");
        size_t pairs = 0;
        for (size_t other = 0; other < count; other++) {
            pairs += strcmp(bigip_label_value(units[other].labels, "site"), site) == 0;
        }
        if (pairs == 1 && bigip_label_value(units[index].labels, "anycast")) {
            bigip_answer_text(answer, "%s has only one T3 pair", site);
        }
    }
}

static const bigip_function shared = {.name = "shared", .ask = check_shared};
static const bigip_function servers = {.name = "servers", .ask = check_servers};
static const bigip_function exits = {.name = "exits", .ask = check_exits};
```

**The error**

```c
// Gives the violations in the error. Returns true if the changes obey the rules.
bool check_portal(bigip_error **error) {
    const bigip_change changes[] = {
        {.action = BIGIP_CREATE, .unit = "shared", .kind = "ltm/pool", .path = "/acme/portal",
         .members = BIGIP_MEMBERS({.endpoint = "10.2.0.9%1:8443"}, {.endpoint = "10.2.0.9%2:8443"})},
        {.action = BIGIP_CREATE, .unit = "shared", .kind = "ltm/virtual", .path = "/acme/portal",
         .uses = BIGIP_NAMES("/Common/tls-modern", "/Common/tls-old")},
        {.action = BIGIP_MODIFY, .unit = "shared", .kind = "ltm/profile/http", .path = "/Common/http-xff"},
    };
    bigip_estate *estate = msp();
    bigip_snapshot *snapshot = estate ? bigip_estate_snapshot(estate, error) : NULL;
    bigip_placement *portal = snapshot ? bigip_snapshot_place(snapshot, &(bigip_demand){
        .application = "portal", .roles = BIGIP_NAMES("acme"), .addresses = BIGIP_NAMES("10.1.0.5")}, error) : NULL;
    // A plan does this before it writes.
    const bool obeyed = portal && bigip_snapshot_check_rules(snapshot, portal, changes, 3, error);
    bigip_placement_free(portal);
    bigip_snapshot_free(snapshot);
    bigip_estate_free(estate);
    return obeyed;
}

void print_refusals(void) {
    bigip_error *error = NULL;
    if (check_portal(&error)) return;
    for (size_t index = 0; error && index < bigip_error_violation_count(error); index++) {
        fprintf(stderr, "%s\n", bigip_error_violation_message(error, index));
    }
    bigip_error_free(error);
}
```

**Save and load**

```c
bool save(const bigip_estate *estate, const char *path, bigip_error **error) {
    char *definition = bigip_estate_write(estate, error);
    FILE *file = definition ? fopen(path, "w") : NULL;
    bool written = file && fputs(definition, file) >= 0;
    if (file) written = fclose(file) == 0 && written;
    free(definition);
    return written;
}

bigip_estate *load(const char *definition, bigip_error **error) {
    return bigip_estate_read(definition, BIGIP_FUNCTIONS(&pair, &ring, &size, &headroom, &free_addresses, &elastic,
                                                         &servers, &exits), error);
}
```

## Tcl

A function is a command prefix. The definition is a script, and `ha-pair` is an ordinary procedure of the user.

**A definition with functions**

```tcl
set ::managements {lb-a 192.0.2.11 lb-b 192.0.2.12} ;# from the CMDB
set ::insides {203.0.113.10 10.0.0.10} ;# from the firewall

proc find {table key default} {
    if {[dict exists $table $key]} { dict get $table $key } else { return $default }
}

proc management {device} { find $::managements [dict get $device name] {} }

proc resolve {host} {
    set token [dns::resolve $host -type A]
    try {
        dns::wait $token
        if {[dns::status $token] ne "ok"} { error "$host: [dns::error $token]" }
        dns::address $token
    } finally {
        dns::cleanup $token
    }
}

proc inward {flow} { find $::insides [dict get $flow destination address] {} }
proc outward {endpoint} { dict keys [dict filter $::insides value [dict get $endpoint address]] }

proc lookups {} {
    bigip::estate::define lookups {
        space internet
        space dmz
        device fw -kind firewall
        ha-pair lb -space dmz -address-from management
        dns-zone example -space internet -records resolve
        nat firewall -at fw -outside-space internet -inside-space dmz -translate inward -publish outward
    }
}

proc place-by-name {} {
    set shop [[[lookups] snapshot] place shop lb -hosts shop.example]
    # DNS gives 203.0.113.10, and the firewall changes it to 10.0.0.10.
    dict get [lindex [$shop units lb] 0] addresses
}
```

**Functions for placement**

```tcl
set ::pairs {{fra 198.51.100.10} fra-t1-2} ;# from NetBox
set ::rings {fra-t2-0007 early} ;# from ServiceNow
set ::sizes {shop 8 search 40}
set ::busy {fra-t2-0011 85}

proc pair {part} { find $::pairs [list [dict get $part part] [dict get $part address]] {} }
proc ring {name device} { string equal [find $::rings [dict get $device name] stable] $name }
proc size {part} { find $::sizes [dict get $part application] 4 }
proc headroom {unit} { expr {100 - [find $::busy [dict get $unit name] 0]} }
```

**Rules**

```tcl
set ::shared_objects {/Common/tls-modern /Common/http-xff}
set ::closed {10.0.0.0/8 172.16.0.0/12 192.168.0.0/16 100.64.0.0/10}

# A customer can use these objects of /Common, and no others.
proc shared {change} {
    set faults {}
    foreach path [dict get $change uses] {
        if {[string match /Common/* $path] && $path ni $::shared_objects} {
            lappend faults "[dict get $change path] uses $path"
        }
    }
    return $faults
}

# The servers are on the internet, so a pool has no RFC 1918 address and no management address.
proc servers {change} {
    set faults {}
    foreach member [dict get $change members] {
        set address [dict get $member address]
        if {[bigip::estate::within $address $::closed]} {
            lappend faults "[dict get $change path] has the member $address"
        }
    }
    return $faults
}

# If one T3 pair fails, an anycast site must have another.
proc exits {placement} {
    set pairs {}
    foreach unit [$placement units t3] {
        if {[dict exists $unit labels anycast]} { dict incr pairs [dict get $unit labels site] }
    }
    lmap {site count} $pairs {
        if {$count > 1} continue
        string cat $site " has only one T3 pair"
    }
}
```

**The error**

```tcl
proc check-portal {} {
    set snapshot [[msp] snapshot]
    set portal [$snapshot place portal acme -addresses 10.1.0.5]
    set changes {
        {create shared "ltm/pool" /acme/portal -members {10.2.0.9%1:8443 10.2.0.9%2:8443}}
        {create shared "ltm/virtual" /acme/portal -uses {/Common/tls-modern /Common/tls-old}}
        {modify shared "ltm/profile/http" /Common/http-xff}
    }
    try {
        $snapshot check_rules $portal $changes ;# a plan does this before it writes
    } trap {BIGIP INVALID bigip.estate.rule-violated} {- options} {
        lmap violation [dict get [lindex [dict get $options -errorcode] 3] violations] { dict get $violation message }
    }
}
```

**Save and load**

```tcl
proc save {estate path} {
    set file [open $path w]
    puts -nonewline $file [bigip::estate::text $estate]
    close $file
}

proc load-estate {path} {
    set file [open $path]
    set text [read $file]
    close $file
    bigip::estate::read $text -functions {pair ring size headroom free elastic servers exits}
}
```
