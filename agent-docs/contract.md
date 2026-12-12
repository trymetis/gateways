# Gateway contract

The `/v2` HTTP contract every gateway in this repository serves: resources and accounts, discovery, sign-in and password recovery, the profile and avatar, each resource's routes, push, the admin routes, and how the spec is published and versioned. Paths are relative to the repository root.
Workspace rules are in [AGENTS.md](../AGENTS.md); `/v1` lives in the Metis repo's `agent-docs/gateways.md`.

## Rules

### Resources and accounts

- **A gateway serves any of four resources: mail, drive, calendar and contacts.** None is required, mail included.
- **A resource is served to every account or to none.** Each account holds exactly one of each served resource: one mailbox, one drive, one calendar and one address book, so no route names an account or a resource.
- **Every route of a served resource is required, search included.** The contract has no feature flags and no `501` convention.
  - Metis has no "not supported" state to show; it only falls back in code when one of its adapters lacks a method.
  - Data only some mail providers supply, such as delivery status, is an optional field in a response, never a missing route.
- **An account is `name@domain` on the gateway's domain, whether or not the gateway serves mail.** When it serves mail, the account's mailbox is that address.

### Discovery

- **`GET /v2/health` is public and answers `{ "ok": true }`**, with no push flag and no domain, so it reveals nothing to an uptime check.
- **`GET /v2/capabilities` answers the domain and the served resources to any valid token**: an account's access token or the admin token.
  - The body is `{ "domain": "example.org", "resources": ["mail", "drive", "calendar"] }`; a resource not listed is not served.
  - Metis compares `domain` with its server entry when it connects.
- **Before sign-in, the resources come from `scopes_supported` in `/.well-known/oauth-authorization-server`.** Each scope is named after its resource.

### Sign-in

- **The gateway is an OAuth authorization server, and one grant is one account.** Access tokens are short-lived and come with a refresh token.
- **Each gateway keeps its own accounts, created by the admin, who may set the first password and never changes it afterwards.**
- **The gateway serves two pages, both minimal HTML with no JavaScript**, served the same way on the Worker, Lambda and the container.
  - `GET /oauth/authorize`: the user signs in with the account name and password, then consents on a step naming the client and the requested scopes, with Allow and Deny.
  - `GET /account/password?token=`: the user sets a new password with the account name, a token and the new password; `token` prefills the token field.
- **`/account/password` takes either a one-time link token from the admin or a recovery code, and tells them apart by format.**
  - A link token carries a fixed prefix (`link_…`) and long random text; it belongs to one account, expires, and works once.
  - A recovery code is short groups (`XXXX-XXXX-XXXX`) and works once.
  - The account name is always typed, because a recovery code means nothing without its account and a leaked link is useless without the name.
- **Each time a password is set, a new set of recovery codes is shown once and the old set stops working.** The gateway stores only their sha256 hashes.
  - A first password set by the admin returns the codes in the create response, for the admin to hand over with the password.
  - A password set on `/account/password` shows them on the page.
- **Only registered clients reach the page.** An unknown client id, or a redirect URL the client did not register, is refused before the page renders.
- **The admin registers each client with a name and its redirect URLs, and gets a client id and a secret.** The secret is shown once and stored as a sha256 hash.
- **Metis keeps each gateway's client id and secret in that gateway's entry in `METIS_GATEWAY_SERVERS`, next to its endpoint**, because each gateway is its own OAuth server. The `metis` CLI writes them, or the operator does by hand.
- **The admin token manages the gateway and reads capabilities; every account and resource route refuses it.**

### Profile and avatar

- **`GET /v2/account` answers `{ id, name, email, image }`**, the profile Metis's OAuth drivers read right after sign-in; `email` is the account's `name@domain`.
- **Every account has a generated avatar**, an SVG the gateway draws from the account's name.
- **An uploaded avatar is a 128×128 WebP of at most 32 KB, stored in the gateway's database**, so every gateway accepts uploads and the route is required.
  - The gateway reads only the WebP header to check the format and size, and never encodes an image; Rust's `image` crate encodes WebP lossless only.
  - Metis shrinks the picked image before sending it, as it does workspace logos.
- **`image` is a data URL**: the uploaded WebP, otherwise the generated SVG. Metis shows the stored string in the browser, where no token is sent.

### Push

- **Push is required for every served resource, with one registration per account.** `PUT /v2/push { url, secret }` and `DELETE /v2/push` take an account token.
- **A callback is stored only after it answers a signed challenge.** The URL is `https` with no credentials or fragment, and the 200 body must be the HMAC-SHA256 of the nonce under the secret.
- **Every push and challenge is signed with the registration's secret**: `Metis-Push-Timestamp` (Unix seconds) and `Metis-Push-Signature: sha256=<HMAC of "<timestamp>.<body>">`, checked within a 300 s window.
- **A push names the resource and the change**: `{ "type": "change", "resource", "id", "kind", "at", "missedSince"? }`, where `kind` is `created`, `updated` or `deleted`.
- **A failed push sets the registration's failing time; the next delivered push carries it as `missedSince` and clears it; a `410` deletes the registration.**
- **Each resource has `GET /v2/<resource>/changes?since=`**, the catch-up listing Metis reads after `missedSince`.

### Drive

- **Drive ids are opaque and survive renames and moves.**
- **A copy is a new entry pointing at the same stored file**, so no bytes move and a stored file is deleted only when no entry points at it.
- **The gateway decides per request how file bytes move, and Metis handles both kinds.**
  - An upload answers presigned part URLs or gateway part URLs; a download streams through the gateway or redirects to a presigned link.
  - Lambda takes at most 6 MB per request and a Worker request at most 100 MB, so those gateways send large files by presigned links or in parts.

### Spec and versioning

- **The path is the version**: any gateway speaking `/v2` works with any Metis release speaking `/v2`, and neither names the other's version.
- **The OpenAPI spec is generated from this repository's code and committed as `spec/openapi.json`.** A test regenerates it and fails when the committed file differs.
- **A breaking change inside `/v2` fails CI** (`oasdiff breaking` against the last release tag); it belongs in a new path version.
- **The Metis repo keeps a byte-identical copy of the spec, pinned to a tag of this repository**, and its CI fails when the copy differs from the spec at that tag. Moving the pin is the only way the copy changes.
- **A path version is deprecated in one Metis release and removed in the next semver-breaking one**: the next major, or the next minor while Metis is 0.x. `/v1` follows this rule, frozen in the Metis repo.

## How it works

- **Connecting a gateway to Metis.**
  1. The operator registers Metis as a client with the admin token, through the `metis` CLI or by hand, and puts the endpoint, client id and secret in the gateway's server entry.
  2. Metis reads `/.well-known/oauth-authorization-server` and asks for the scopes in `scopes_supported`.
  3. The user signs in and consents on the gateway's page, and Metis exchanges the code for tokens.
  4. Metis reads `/v2/account` for the profile, reads `/v2/capabilities`, checks the domain, and registers its push callback.
  5. Metis calls each resource's routes, and after a push carrying `missedSince` it reads that resource's `changes?since=`.
- **Setting up and recovering a password.**
  1. The admin creates the account either with a first password, handing the user the password and the recovery codes the response returns, or without one, asking for a link to `/account/password?token=link_…`.
  2. With a link, the user types the account name and a new password, and keeps the recovery codes the page shows.
  3. A user who forgets the password, or wants to change it, opens `/account/password` and enters a recovery code, or asks the admin for a new link.
- **Admin routes** take the admin token:

| Route                                  | Does                                                              |
| -------------------------------------- | ----------------------------------------------------------------- |
| `POST /v2/admin/clients`               | `{ name, redirectUris }` → `{ clientId, clientSecret }`           |
| `GET /v2/admin/clients`                | lists clients, without secrets                                    |
| `DELETE /v2/admin/clients/{id}`        | removes a client and revokes its grants                           |
| `POST /v2/admin/accounts`              | `{ name, password? }` → `{ recoveryCodes? }`, codes when a password is set |
| `GET /v2/admin/accounts`               | lists accounts                                                    |
| `POST /v2/admin/accounts/{name}/link`  | → `{ url }`, a one-time link to `/account/password?token=link_…`  |
| `DELETE /v2/admin/accounts/{name}`     | removes an account and its grants                                 |

- **Account routes** take the account's access token:

| Route                         | Does                                                          |
| ----------------------------- | ------------------------------------------------------------- |
| `GET /v2/account`             | `{ id, name, email, image }`                                  |
| `PUT /v2/account/avatar`      | a 128×128 WebP of at most 32 KB; replaces the generated one   |
| `DELETE /v2/account/avatar`   | goes back to the generated avatar                             |
| `GET /v2/capabilities`        | `{ domain, resources }`; the admin token reads it too         |
| `PUT /v2/push`                | `{ url, secret }` registers the account's push callback       |
| `DELETE /v2/push`             | removes it                                                    |

- **OAuth routes** take Metis's client id and secret:

| Route                 | Does                                                  |
| --------------------- | ----------------------------------------------------- |
| `POST /oauth/token`   | exchanges a code or a refresh token for tokens        |
| `POST /oauth/revoke`  | revokes a token                                       |

- **Mail** (`/v2/mail`):

| Route                                          | Does                                                                     |
| ---------------------------------------------- | ------------------------------------------------------------------------ |
| `GET /v2/mail/messages?folder&cursor&limit`    | lists a folder                                                           |
| `GET /v2/mail/messages/{id}`                   | one message, with unsubscribe info and delivery status where reported   |
| `PATCH /v2/mail/messages/{id}`                 | `{ read?, starred?, folder? }`; archive, restore and trash are moves     |
| `POST /v2/mail/messages/batch`                 | `{ ids, read?, starred?, folder? }`                                      |
| `DELETE /v2/mail/messages/{id}`                | moves to trash, or deletes for good from trash                           |
| `GET /v2/mail/messages/{id}/raw`               | the raw message                                                          |
| `GET /v2/mail/messages/{id}/headers?name=`     | named headers                                                            |
| `GET /v2/mail/messages/{id}/attachments/{aid}` | one attachment                                                           |
| `GET /v2/mail/threads?folder&cursor`           | lists threads                                                            |
| `GET /v2/mail/threads/{id}`                    | one thread                                                               |
| `POST /v2/mail/search`                         | structured search                                                        |
| `POST /v2/mail/drafts`                         | creates a draft                                                          |
| `PUT /v2/mail/drafts/{id}`                     | replaces a draft                                                         |
| `DELETE /v2/mail/drafts/{id}`                  | deletes a draft                                                          |
| `POST /v2/mail/drafts/{id}/send`               | sends a draft                                                            |
| `POST /v2/mail/send`                           | sends a message                                                          |
| `GET /v2/mail/changes?since=`                  | catch-up listing                                                         |

- **Drive** (`/v2/drive`):

| Route                                   | Does                                                                   |
| --------------------------------------- | ---------------------------------------------------------------------- |
| `GET /v2/drive/entries?parent&cursor`   | lists a folder; no `parent` is the root                                |
| `GET /v2/drive/entries/{id}`            | one entry                                                              |
| `POST /v2/drive/folders`                | `{ parent, name }`                                                     |
| `PATCH /v2/drive/entries/{id}`          | `{ name?, parent? }`; rename and move in one call                      |
| `POST /v2/drive/entries/{id}/copy`      | `{ parent, name? }`                                                    |
| `DELETE /v2/drive/entries/{id}`         | deletes an entry                                                       |
| `GET /v2/drive/entries/{id}/content`    | streams the file or redirects to a presigned link                      |
| `POST /v2/drive/uploads`                | `{ parent, name, size, type }` → presigned or gateway part URLs        |
| `PUT /v2/drive/uploads/{id}/parts/{n}`  | one part, when the target is the gateway                               |
| `POST /v2/drive/uploads/{id}/complete`  | finishes the upload → the new entry                                    |
| `POST /v2/drive/search`                 | structured search                                                      |
| `GET /v2/drive/quota`                   | used and total bytes                                                   |
| `GET /v2/drive/changes?since=`          | catch-up listing                                                       |

- **Calendar** (`/v2/calendar`):

| Route                                        | Does                          |
| -------------------------------------------- | ----------------------------- |
| `GET /v2/calendar/events?from&to&cursor`     | lists events in a range       |
| `POST /v2/calendar/events`                   | creates an event              |
| `GET /v2/calendar/events/{id}`               | one event                     |
| `PATCH /v2/calendar/events/{id}`             | changes an event              |
| `DELETE /v2/calendar/events/{id}`            | deletes an event              |
| `POST /v2/calendar/events/{id}/respond`      | answers an invitation         |
| `POST /v2/calendar/search`                   | structured search             |
| `GET /v2/calendar/changes?since=`            | catch-up listing              |

- **Contacts** (`/v2/contacts`):

| Route                                  | Does                               |
| -------------------------------------- | ---------------------------------- |
| `GET /v2/contacts/cards?cursor`        | lists contacts                     |
| `POST /v2/contacts/cards`              | creates a contact                  |
| `GET /v2/contacts/cards/{id}`          | one contact                        |
| `PUT /v2/contacts/cards/{id}`          | replaces a contact                 |
| `DELETE /v2/contacts/cards/{id}`       | deletes a contact                  |
| `POST /v2/contacts/lookup`             | `{ emails }` → matching contacts   |
| `GET /v2/contacts/groups`              | lists groups                       |
| `GET /v2/contacts/changes?since=`      | catch-up listing                   |

## Deliberate limits

- **A gateway that cannot serve every route of a resource cannot offer that resource.** There is no partial resource.
- **An account holds one calendar and one address book.** A second calendar or address book is a second account.
- **Accounts exist only when the admin creates them.** No one signs themselves up.
- **There is no change-password page.** A user changes a password, known or forgotten, by spending a recovery code on `/account/password` or with a new link from the admin.