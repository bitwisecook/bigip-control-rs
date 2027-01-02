# Go objects: types for each kind

[Go adaptor](index.md) · [Go manual](../../index.md) · [Source](../../../objects/doc.go)

The package `objects` has a type for each kind of the catalogue, such as
`objects.LTMVirtual` and `objects.SysFileSSLCert`. Each field is a method with the type
of its value, and each link is a method that gives the other object. A call here does no
I/O: only `Device.Load` reads.

## Follow the links

This program goes from a virtual server to the certificate and the key of its client SSL
profiles. It shows the serial number, and compares the two.

<!-- example: source bindings/go/examples/adaptor/certificate-path/main.go -->

| Function | Result |
| --- | --- |
| `objects.Get[T](view, name)` | The object of a name. The error matches `bigip.ErrNotFound` if the device does not have it. |
| `objects.All[T](view)` | Each object of a kind. An empty slice is a proof that the device has none. |
| `objects.Find(view, key)` | The object of a key of any kind, as an `objects.Object`. |
| `objects.At[T](name)` | The name of an object of a kind. It needs no view. |
| `objects.Of[T](links)` | The links that lead to objects of one kind. |

A `Kind` constant has the catalogue name of each type for `LoadOptions.Kinds`, such as
`objects.KindLTMVirtual`. The paths of `LoadOptions.Follow` have the catalogue names of the
fields, such as `profiles.cert-key-chain.cert`. The documentation of each method shows its
name.

## Values

| Value on the BIG-IP | Go type |
| --- | --- |
| Text, integer | `string`, `int64` |
| `enabled` or `disabled`, `yes` or `no` | `bool` |
| One word of a list | A type of the field, such as `objects.LTMPoolServiceDownAction`, with a constant for each word. `Known` is false for a word of a later version. |
| An integer or a word, such as `indefinite` | `objects.Number` |
| Date and time | `time.Time` in UTC |
| Address, address with port, network | `model.Address`, `model.Destination`, `model.Network`, each with its route domain |
| Destination of a monitor, such as `*:80` | `model.ProbeTarget` |
| Monitor rule | `objects.MonitorRule` |

Each method returns the value and an error:

```go
// The error tells three cases apart. Only the last one is a problem.
description, err := pool.Description()
switch {
case err == nil:
	fmt.Println(description)
case errors.Is(err, objects.ErrNotSet):
	// The device shows that the pool has no description.
	fmt.Println("no description")
default:
	// The load did not read the field, or this driver cannot give it.
	return err
}
```

## Links and parts

A field that leads to one object has two methods. `DefaultPool` returns the pool, and
`DefaultPoolLink` returns the link with its state. The link has the name of the pool also
when the load did not read the pool.

A field that leads to many objects returns `objects.Links`. One link that leads to no object
does not hide the others:

```go
// Range over the profiles of the virtual server, in the order of the device.
for profile, err := range server.Profiles().All() {
	if err != nil {
		// This profile is not in the view. The others can be there, thus continue.
		fmt.Println("skipped:", err)
		continue
	}

	// A profile can have one of many kinds. Use a type switch to get its own methods.
	switch profile := profile.(type) {
	case objects.LTMProfileClientSSL:
		fmt.Println("client SSL", profile.Name())
	case objects.LTMProfileHTTP:
		fmt.Println("HTTP", profile.Name())
	}
}
```

- `Links.Slice` returns every object, or the first error. `Links.Names` returns the names and
  needs no other object. `Links.States` returns each link with its reason.
- `Links` with settings also have a method for the settings: `ProfilesEntries` gives the side of
  each profile, `clientside` or `serverside`.
- `objects.Parts` are the parts of an object by name, such as the members of a pool. `Members`
  returns an error if the driver did not give the full list. Thus an empty list is a proof.
- `UsedBy` returns each object that has a link to an object. `Users.Complete` is false if the load
  did not read every kind that can have such a link.
- Two objects are equal with `==` if they are the same object of the same view.

## Change an object

A function such as `objects.EditLTMPool` changes an object in a transaction:

```go
// Start a change. The request identifier lets the program find the change after a crash.
tx, err := device.Transaction("change-1")
if err != nil {
	return err
}
defer tx.Close()

// Edit the pool and one of its members. No step here writes to the device.
edit := objects.EditLTMPool(tx, pool)
edit.SetServiceDownAction(objects.LTMPoolServiceDownActionReset).ClearSlowRampTime()
edit.Members("web1:80").SetRatio(5)

// A link takes an object of the correct kind, or its name. Another kind does not compile.
objects.EditLTMVirtual(tx, objects.At[objects.LTMVirtual]("/Shop/checkout")).SetDefaultPool(pool)

// Write the changes, and wait for the result. A wrong edit above gives its error here.
outcome, err := tx.Commit(ctx)
if err != nil {
	return err
}
defer outcome.Close()
```

A `Set` method sets a field, and a `Clear` method gives it its default. The first wrong edit
stops the transaction: `Preview`, `Qualify` and `Commit` return its error, and nothing goes to the
device. `Transaction.Err` returns it before that.
