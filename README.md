# Metis gateways

Self-hosted servers that give the accounts on your domain mail, a drive, a calendar and contacts, for [Metis Suite](https://github.com/trymetis/metis) or any other client of their HTTP API.

A gateway keeps its own accounts and data, and signs people in on its own page through OAuth. Your mail provider only carries the messages.

## The gateways

| Gateway | Runs as | Mail through | Database | Files |
| --- | --- | --- | --- | --- |
| [Resend](agent-docs/resend.md) | a container or a Linux binary | Resend | SQLite, libSQL, Turso or Postgres | a directory or S3 |
| [Amazon SES](agent-docs/ses.md) | an AWS Lambda function | Amazon SES | Postgres, SQLite, libSQL or Turso | S3 or a directory |
| [Cloudflare](agent-docs/cloudflare.md) | a Cloudflare Worker | Email Routing and Email Sending | D1 | R2 |

All three serve the same `/v2` API. Its routes are in [spec/openapi.json](spec/openapi.json), and its rules in [agent-docs/contract.md](agent-docs/contract.md).

## Run the Resend gateway from source

You need a domain set up in Resend, [rustup](https://rustup.rs), and a C compiler. Rustup installs the pinned toolchain on the first build.

1. Install the Tailwind CSS version the pages are built with, and build:

   ```bash
   .github/scripts/tailwind.sh
   cargo build --release -p metis-gateway-resend
   ```

2. Make the keys. Keep the admin key: the gateway stores only its hash.

   ```bash
   admin_key="mgk_$(openssl rand -hex 32)"; echo "$admin_key"
   export GATEWAY_ADMIN_KEY_SHA256="$(printf %s "$admin_key" | sha256sum | cut -d' ' -f1)"
   export GATEWAY_TOKEN_KEY="$(openssl rand 32 | basenc --base64url | tr -d '=\n')"
   export GATEWAY_SIGNING_KEYS="$(openssl rand 32 | basenc --base64url | tr -d '=\n')"
   ```

3. Set the rest and start it. It listens on port 8080, or at the address in `RESEND_LISTEN`, such as `0.0.0.0:9000`. It expects HTTPS in front of it, unless its own address is on a private network, such as `http://gateway:9000`.

   ```bash
   export GATEWAY_DOMAIN=example.com GATEWAY_URL=https://gateway.example.com
   export RESEND_API_KEY=re_… RESEND_WEBHOOK_SECRET=whsec_…
   export DATABASE_PATH=./gateway.db BLOB_DIRECTORY=./blobs
   target/release/metis-gateway-resend
   ```

4. In Resend, add a webhook to `https://gateway.example.com/resend/webhook` for received emails and delivery events. Without one, leave `RESEND_WEBHOOK_SECRET` unset: the gateway then asks Resend for new mail itself, and does not learn whether sent mail was delivered.

5. Create an account. The answer holds its recovery codes, which are shown once.

   ```bash
   curl https://gateway.example.com/v2/admin/accounts \
     -H "Authorization: Bearer $admin_key" -H 'Content-Type: application/json' \
     -d '{ "name": "ana", "password": "a long password of your own" }'
   ```

An app that connects to the gateway needs a client, created at `/v2/admin/clients` with the same key. A person then signs in on the gateway's page, or gives the app an account token, created at `/v2/admin/accounts/<name>/tokens`.

## Development

[AGENTS.md](AGENTS.md) holds the rules every change follows and the checks to run, and [agent-docs/](agent-docs/) explains each part, starting with [the architecture](agent-docs/architecture.md).

## Security

Report a vulnerability by email, never in a public issue: see [SECURITY.md](SECURITY.md).

## Licence

[AGPL-3.0-or-later](LICENSE). [NOTICE](NOTICE) lists the copied material and its licences.
