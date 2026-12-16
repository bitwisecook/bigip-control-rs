# Client

[Java manual](index.md#api-reference)

Runs requests of the binding protocol in the bigip-control-bridge program. Each
call starts one process, and the program gets the request on its standard input.

## Constructor Details

### Client

```java
public Client(String executable)
```

Selects the bridge program.

Parameters:

`executable` - path of bigip-control-bridge, or its name on PATH

## Method Details

### invoke

```java
public String invoke(String request) throws IOException, InterruptedException
```

Runs one request and waits for the reply. The limit for a request is 16 MiB,
and the limit for a reply is 64 MiB.

Parameters:

`request` - JSON request for protocol version 1

Returns:

The JSON reply, which contains the error if the bridge rejected the operation

Throws:

[`IOException`](https://docs.oracle.com/en/java/javase/21/docs/api/java.base/java/io/IOException.html
"class or interface in java.io") - if the process fails or the reply is too
large

[`InterruptedException`](https://docs.oracle.com/en/java/javase/21/docs/api/java.base/java/lang/InterruptedException.html
"class or interface in java.lang") - if another thread interrupts the wait

The [package example](index.md#api-reference) makes a client and prints the
reply.
