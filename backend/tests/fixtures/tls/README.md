# TLS test fixtures

Throwaway certificates **used only by the backend's TLS
tests** (`tests/tls.rs`, and the unit tests in `src/tls.rs`).
They are not real credentials, protect nothing, and must
never be deployed.

Two tiers, because a verifying client (webpki) will not
accept a CA certificate as the server's end-entity
certificate — the setup a real deployment has:

- `ca.pem` / `ca.key.pem` — a self-signed test CA. The
  WebSocket test trusts `ca.pem` as its root store.
- `cert.pem` — the server's certificate (`CN=localhost`,
  SANs for the loopback names), signed by the test CA, with
  the CA certificate appended (a fullchain file, the shape
  the fork's `httpsCert` names for Let's Encrypt). The
  backend under test loads this as `httpsCert`.
- `key.pem` — the server's private key (`httpsCertKey`).

Generated with (see `server-ext.cnf` for the server
certificate's extensions):

```sh
openssl req -x509 -newkey rsa:2048 -keyout ca.key.pem -out ca.pem \
  -days 36500 -nodes -subj "/CN=reflexion test CA" \
  -addext "basicConstraints=critical,CA:TRUE" \
  -addext "keyUsage=critical,keyCertSign,cRLSign"
openssl req -newkey rsa:2048 -keyout key.pem -out server.csr \
  -nodes -subj "/CN=localhost"
openssl x509 -req -in server.csr -CA ca.pem -CAkey ca.key.pem \
  -CAcreateserial -out server.pem -days 36500 \
  -extfile server-ext.cnf -extensions v3
cat server.pem ca.pem > cert.pem
```

The long validity keeps the tests from expiring.
