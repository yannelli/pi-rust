# llhttp 9.3.0

The generated C sources of [llhttp](https://github.com/nodejs/llhttp) 9.3.0, the HTTP/1 parser that
Node 22.22.2 ships in `deps/llhttp`. `crates/pi-llhttp` builds them.

The files come unchanged from the release tarball
`https://github.com/nodejs/llhttp/archive/refs/tags/release/v9.3.0.tar.gz`
(SHA-256 `1a2b45cb8dda7082b307d336607023aa65549d6f060da1d246b1313da22b685a`):
`include/llhttp.h`, `src/api.c`, `src/http.c`, `src/llhttp.c`, and `LICENSE` (MIT). To update,
replace them with the same files from the release that Node ships, and update `VERSION` in
`crates/pi-llhttp/src/lib.rs`.
