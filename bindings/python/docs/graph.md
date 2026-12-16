# Graph

[Python manual](index.md#api-reference)

An immutable view of one configuration snapshot. Create it from SCF text or from a saved file.

## Example

```python
from bigip_control import Graph

graph = Graph.from_scf("ltm pool /Common/backend { }", authority="east")
assert graph.pool("/Common/backend").path == "/Common/backend"
```

## from_scf

```python
@staticmethod
def from_scf(source: str, *, authority: str='default') -> Graph
```

Parse SCF text. The authority is the name of the configuration source. The default is `default`.

## from_archive

```python
@staticmethod
def from_archive(path: str | PathLike[str], *, format: Literal['scf', 'ucs', 'qkview'], authority: str='default', passphrase: str | None=None) -> Graph
```

Open a file as `scf`, `ucs` or `qkview`. For an encrypted UCS, pass the passphrase. The graph contains only the configuration members that the library recognises. Raises `ValueError` if the library cannot open the archive.

## archive_sha256

```python
archive_sha256: str | None
```

SHA-256 of the original archive bytes, or `None` for a graph from SCF text.

## archive_members

```python
archive_members: list[str] | None
```

Paths of the configuration members in the archive, or `None` if the snapshot has no container.

## virtual_server

```python
def virtual_server(self, path: str) -> VirtualServer
```

Find a virtual server by its qualified path. Raises `LookupError` if the snapshot does not contain it.

Types [`VirtualServer`](virtual-server.md).

## pool

```python
def pool(self, path: str) -> Pool
```

Find a pool by its qualified path. Raises `LookupError` if the snapshot does not contain it.

Types [`Pool`](pool.md).

## pool_link

```python
def pool_link(self, virtual_server: VirtualServer) -> PoolLink | None
```

Return the link to the configured default pool, also if the link is unresolved. Returns `None` if there is no default pool.

Types [`PoolLink`](pool-link.md), [`VirtualServer`](virtual-server.md).

## pool_links

```python
def pool_links(self, virtual_server: VirtualServer) -> list[PoolLink]
```

Return the pool links of the virtual server and of its iRules and policies. The virtual server must come from this graph. If it does not, the call raises `ValueError`.

Types [`PoolLink`](pool-link.md), [`VirtualServer`](virtual-server.md).

## pools

```python
def pools(self, virtual_server: VirtualServer) -> list[Pool]
```

Return each resolved pool one time, in the order of its first link.

Types [`Pool`](pool.md), [`VirtualServer`](virtual-server.md).
