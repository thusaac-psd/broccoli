# HTTPS With the Gateway

The `gateway` role is one Caddy in front of one or more server machines. Give it
a domain and it serves HTTPS with a Let's Encrypt certificate it gets and renews
itself; without one it serves plain HTTP on port 80, for a LAN.

For a venue with no internet, Let's Encrypt cannot reach the gateway: use the
air-gap bundle's internal CA instead
([airgap-deployment.md](airgap-deployment.md)).

## Before You Install

1. Point an A (or AAAA) record for the domain at the gateway machine.
2. Open ports 80 and 443 on it to the internet: Let's Encrypt checks the domain
   over port 80, and browsers arrive on 443.
3. Run the gateway on a machine with no server on it (see "Trusted Proxies").

## Install

```bash
BROCCOLI_UPSTREAMS='10.0.0.21:3000 10.0.0.22:3000' \
  BROCCOLI_DOMAIN=judge.example.com ./install.sh gateway
```

Run interactively, `./install.sh gateway` asks for both. Upstreams are the
servers' private addresses with port 3000; a name is resolved on the gateway
machine when you install. Caddy gets the certificate as it starts, redirects
port 80 to HTTPS, and renews the certificate before it expires.

To add a domain to a gateway already serving HTTP, or to change the servers, run
the same command again: a re-run takes `BROCCOLI_DOMAIN` and
`BROCCOLI_UPSTREAMS` given for that run and keeps the rest of `.env.gateway`. To
go back to plain HTTP, empty `BROCCOLI_DOMAIN` in `.env.gateway` and re-run.

## Trusted Proxies

Every server node behind the gateway must trust the gateway's address, and only
that address, for `X-Forwarded-For`. Without it, login and register rate limits
key on the gateway and the whole venue shares one budget; with a wider range,
any client inside it can forge its address. `install.sh gateway` prints the
addresses its upstreams see it as. On each server node run:

```bash
BROCCOLI_GATEWAY_HOSTS='10.0.0.5' ./install.sh server
```

which writes `BROCCOLI__SERVER__TRUSTED_PROXIES='["10.0.0.5/32"]'` into
`.env.server`. The server then marks its session cookie `Secure` on requests the
gateway forwards as HTTPS. A server on the gateway's own machine sees the
gateway's Docker bridge address instead of its LAN one, which is why the gateway
gets a machine of its own.

Keep the servers' port 3000 reachable from the gateway and closed to everyone
else, so browsers reach them only through the gateway.

## Troubleshooting

On the gateway node:

```bash
docker compose --env-file .env.gateway -f docker-compose.gateway.yaml logs --tail=100 gateway
```

- `no solvers available` or `timeout during connect` in the log: Let's Encrypt
  could not reach port 80 for the domain. Check the DNS record and the firewall;
  Caddy keeps retrying on its own.
- A `502` page: no server is ready. Check each server's
  `curl -fsS http://127.0.0.1:3000/readyz` on that node, and its log:
  `docker compose --env-file .env.server -f docker-compose.server.yaml logs --tail=200 server`.
