# From a virtual server to its certificate and key

Three virtual servers in a saved configuration, and the files of their certificates and keys.

| Virtual server | Certificate | Key | Result |
| --- | --- | --- | --- |
| `/Shop/checkout` | `shop.crt`, serial `4A0FC301` | `shop.key` | a pair |
| `/Shop/mismatch` | `old.crt`, serial `9B21` | `shop.key` | not a pair |
| `/Shop/locked` | `shop.crt` | `locked.key`, with the passphrase `test` | an error, because the key has a passphrase |

OpenSSL made the keys for these tests. They protect nothing. An archive for a test has the certificates and keys in `var/tmp/filestore_temp/files_d/Shop_d/certificate_d` and `certificate_key_d`, with the names that `cache-path` gives.
