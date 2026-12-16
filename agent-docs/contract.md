# Gateway contract

The `/v2` HTTP contract every gateway in this repository serves: resources and accounts, discovery, clients and sign-in, password recovery, the profile and avatar, search, each resource's rules and routes, subscriptions and notifications, errors, the admin routes, and how the spec is published and versioned.
Paths are relative to the repository root.
Workspace rules are in [AGENTS.md](../AGENTS.md), the crates in [architecture.md](architecture.md); `/v1` lives in the Metis repo's `agent-docs/gateways.md`.

## Code map

| Concern                         | Where                                                        |
| ------------------------------- | ------------------------------------------------------------ |
| The traits and their types      | `crates/contract`                                            |
| Reading arriving mail           | `crates/contract/src/mail/parse.rs` → `parse_mail`           |
| Reading a search query          | `crates/contract/src/search.rs` → `parse_search`, `SearchRules` |
| Routes, wire types, OAuth, pages, `ApiDoc` | `crates/api`                                    |
| Writing the spec                | `crates/api/src/bin/openapi.rs` → `spec/openapi.json`        |

## Rules

### Resources and accounts

- **A gateway serves any of four resources: mail, drive, calendar and contacts.** None is required, mail included.
- **A resource is served to every account or to none.** Each account holds exactly one of each served resource: one mailbox, one drive, one calendar and one address book, so no route names an account or a resource.
- **Every route of a served resource is required, search included.** The contract has no feature flags and no `501` convention.
  - Metis has no "not supported" state to show; it only falls back in code when one of its adapters lacks a method.
  - Data only some mail providers supply, such as delivery status, is an optional field in a response, never a missing route.
- **An account is `name@domain` on the gateway's domain, whether or not the gateway serves mail.** When it serves mail, the account's mailbox is that address.

### Wire format

- **Fields of `/v2` and the admin routes are camelCase; the OAuth endpoints use RFC 6749's snake_case** (`access_token`, `error_description`), because OAuth clients expect those names.
- **An optional field is written as `null`, never left out.** A request may leave an optional field out, which reads as `null`.
- **A `PATCH` tells keeping a field from clearing it**: an absent field stays as it is, `null` clears it, and a value sets it.
- **Times are RFC 3339 timestamps in UTC and dates are `YYYY-MM-DD`.**
- **An event time is `{ "date" }` for a whole day, or `{ "dateTime", "timeZone" }` with an IANA zone name.**
  - `dateTime` is either an instant with an offset, where `timeZone` is optional, or a local time with no offset, where `timeZone` is required and the gateway works out the instant from the zone database.
  - Metis's calendar page and workflows send instants ending in `Z`; its agent tools pass the model's text through, which may be a local time.
  - A local time and zone keep a repeating event at the same local hour across daylight-saving changes.
- **A list answers `{ items, next }`**, where `next` is the cursor for the following page or `null`, and `limit` takes a default when absent.
- **Text that ends up in a mail header refuses control characters**: a subject, a display name, an attachment's file name, so a line break cannot add a header.

### Search

- **A search request is `{ "query", "timeZone", "cursor", "limit" }`, where `query` is one string in a fixed syntax.**
  - A term is `tag:value` or `tag:"value"`; inside quotes, `\"` is a quote and `\\` a backslash.
  - Terms join with `AND` and `OR`, `NOT` goes before a term or a group, and parentheses group terms.
  - Terms side by side join with `AND`, and only uppercase `AND`, `OR` and `NOT` are operators, so `and` is a word to search for.
  - `AND` binds tighter than `OR`, as in SQL, Lucene and the liqe syntax Metis searches with, so `a OR b AND c` is `a OR (b AND c)`.
- **`timeZone` is required, an IANA name such as `Europe/Lisbon`; a missing or unknown zone answers `400`.**
- **A calendar search also takes `from` and `to`, and answers the matching occurrences in that range the way the list does.** A repeating event has no single time to match against without a range.
  - `after:` and `before:` take a date, `YYYY-MM-DD`; the parsed query carries the date and the zone, and `SearchQuery::start_of` and `end_of` give a store where a date begins and ends in that zone.
  - Both exclude the date named: `after:D` matches from the start of the day after D, and `before:D` up to the start of D.
- **Each resource defines its own tags, and each tag's value is text, a date or one of a fixed set of words.** A mail search never reaches drive, and a drive search never meets a mail tag.
- **A bare word or a quoted string with no tag searches the resource's default tags and matches when any of them does.**
- **One parser reads every resource's queries: `crates/contract/src/search.rs` → `parse_search`, with the tags and defaults from the term type's `SearchRules`.**
  - `api` calls it, answers an unknown tag or a value of the wrong kind with `400`, and hands the parsed query to the resource's store, which runs all of it.
  - Metis translates its own search into this syntax with one dialect, as it does for each provider, and filters anything the syntax cannot say.

### Errors

- **An error answers `{ "error" }` with a sentence for a person**, and its status says what kind of failure it is:

| Status | Meaning                                                                    |
| ------ | -------------------------------------------------------------------------- |
| `400`  | the request or a value in it is not valid                                  |
| `401`  | no token, or a token the gateway does not know                             |
| `403`  | the wrong kind of credential for the route, or no grant for the account    |
| `404`  | the item does not exist                                                    |
| `409`  | a conflict, such as a name already taken                                   |
| `410`  | a `since` older than the changes the gateway keeps                          |
| `412`  | an `If-Match` that does not match the item's `etag`                        |
| `413`  | the body or the file is too large                                          |
| `429`  | sign-in or `/account/password` is throttled after failed attempts          |
| `502`  | the mail provider refused the message                                      |
| `503`  | the gateway's storage or its mail provider cannot be reached               |

### Mail

- **`DELETE` on a message moves it to trash, or deletes it for good when it is already in trash.** `POST /v2/mail/messages/delete` does the same for many ids in one call.
- **`POST /v2/mail/messages/{id}/restore` moves a message back to the folder it left, or to the inbox when that is unknown**, and answers the folder, because only the gateway knows where the message was.
- **`GET /v2/mail/messages/ids?folder` lists a folder's ids with no summaries**, in large pages, so emptying a folder takes few calls.
- **A draft carries its reply headers as text: `inReplyTo`, a Message-ID, and `references`, a list of them.** The gateway writes them into the message as they are.
  - Metis's composer holds the headers of the message it replies to, and not always the gateway's id for it.
- **A message is sent from the account's address, as `Display Name <name@domain>` when the account has a display name and as the bare address when it has none.**
- **A message the provider delivered but whose Sent copy could not be stored answers `200` with `{ "id": null }`**, because an error there makes the client send it again.
- **Mail arrives only for accounts that exist**; a recipient with no account is dropped, because some providers deliver every address on the domain.
- **The same message arriving twice is stored once per account**, matched by its Message-ID and by the provider's own id where it has one.
- **A message that does not parse stays out of every list and search**: the `Mail` implementation keeps it for the operator to inspect, or drops it, as with spam.
- **A provider's spam or virus verdict files the message in Spam.**
- **Bodies are decoded once, when the message arrives, and each is cut to a maximum length.**
- **A snippet is the start of the HTML's visible text**, read from the opening of its body with invisible filler characters dropped, and of the plain text only when the HTML has none.
- **A thread is keyed by the first Message-ID in `References`, else in `In-Reply-To`, else the message's own.**
- **Sending a draft moves it to Sent under the same id, and deleting a draft moves it to Trash.**

### Discovery

- **`GET /v2/health` is public and answers `{ "ok": true }`**, with no domain and no resources, so it reveals nothing to an uptime check.
- **`GET /v2/capabilities` takes only a client token** and answers `{ "domain", "resources" }`; a resource not listed is not served.
  - A client reads it before any user signs in, to offer the resources the gateway serves; an account token and the admin key are refused.
  - Metis compares `domain` with its server entry.
- **The OAuth metadata at `/.well-known/oauth-authorization-server` lists every scope in `scopes_supported`**: one per resource, named after it, and `subscriptions` for the client token.

### Clients

- **A client is a name, an authorised domain, one redirect URI and a push flag.**
  - `POST /v2/admin/clients { name }` creates it and answers its id and secret; the secret is shown once and stored as a sha256 hash.
  - `PATCH /v2/admin/clients/{id}` sets or changes the domain, the redirect URI and the push flag, because Metis's own domain is often set after the gateway is added.
- **The redirect URI is on the client's authorised domain**, `https`, or plain `http` only when that domain is `localhost`, `127.0.0.1` or `[::1]`, with no credentials and no fragment.
- **Sign-in for a client is refused until its redirect URI is set.**
- **The push flag decides whether the client may create subscriptions.**
- **Metis keeps each gateway's client id and secret in that gateway's entry in `METIS_GATEWAY_SERVERS`, next to its endpoint**, because each gateway is its own OAuth server. The `metis` CLI writes them, or the operator does by hand.

### Sign-in

- **The gateway is an OAuth authorization server.** It serves the authorization code grant, the client credentials grant, refresh, revocation and the metadata document.
- **One authorization code grant is one account for one client.** Its access tokens are short-lived and come with a refresh token that never expires.
- **Authorizing again for a client that holds a grant for the account adds the newly requested scopes to that grant**, which keeps its id, its tokens and its subscriptions.
  - Metis asks only for the scopes of the resources being connected, so adding drive after mail is a second authorization.
  - Consent is skipped when the grant already holds every requested scope.
- **`/oauth/authorize` requires `state`**, the client's value tied to its user's session, so a code stolen from one sign-in cannot be planted in another.
- **Access and refresh tokens are opaque random strings stored as sha256 hashes**, so revoking one deletes a row and no signing key exists.
- **Every token and secret starts with a prefix naming its kind**: `mga_` access, `mgr_` refresh, `mgc_` client token, `mgo_` sign-in code, `mgs_` client secret, `mgk_` admin key and `link_` link token.
  - A leaked one is recognisable, and a token of the wrong kind is refused before any lookup.
- **A refresh token is replaced on every use.** For a short grace period after that, the replaced token answers with the same new pair, so two workers refreshing at once both succeed; after it, using it again revokes the whole grant.
  - The gateway derives each new pair from the old refresh token with its token key, a secret from its environment, so it can answer the same pair again while storing only hashes.
- **The client credentials grant gives a short-lived token that stands for the client, with the `subscriptions` scope only.** It manages the client's subscriptions and reads capabilities, and every account and resource route refuses it.
- **The gateway serves two pages, both minimal HTML with no JavaScript**, served the same way on the Worker, Lambda and the container.
  - `GET /oauth/authorize`: the user signs in with the account name and password, then consents on a step naming the client and the requested scopes, with Allow and Deny.
  - A user signed in on the gateway within the sign-in cookie's lifetime goes straight to consent; the page offers another account.
  - `GET /account/password?token=`: the user sets a new password with the account name, a token and the new password; `token` prefills the token field.
- **`/account/password` takes either a one-time link token from the admin or a recovery code, and tells them apart by format.**
  - A link token is `link_` and random bytes in base64url; it belongs to one account, expires, and works once.
  - A recovery code is Crockford base32 with no separators, and works once. It reads in either case and maps `O` to `0` and `I` and `L` to `1`, so a code copied by eye still works.
  - The account name is always typed, because a recovery code means nothing without its account and a leaked link is useless without the name.
- **Each time a password is set, a new set of recovery codes is shown once and the old set stops working.** The gateway stores only their sha256 hashes.
  - A first password set by the admin returns the codes in the create response, for the admin to hand over with the password.
  - A password set on `/account/password` shows them on the page.
- **A sign-in sets a signed cookie holding the account and an expiry, and the signature covers the account's credential stamp**, so setting a password or deleting the account ends every sign-in at once.
- **Only registered clients reach the sign-in page.** An unknown client id, or a redirect URI other than the client's, is refused before the page renders.
- **The admin key is a static secret, not an OAuth token.** The gateway's environment holds only its sha256 hash, so a leaked environment does not give the key.
  - It manages clients and accounts, and every other route refuses it.

### Accounts

- **Each gateway keeps its own accounts, created by the admin, who may set the first password and never changes it afterwards.**
- **An account name is lowercase letters, digits, dots, hyphens and underscores**, starting and ending with a letter or digit, so `name@domain` is always a valid address.
- **A password's minimum length is the one NIST SP 800-63B sets for a password that is the only factor.**
- **A display name is optional and one line.** The admin sets it when creating the account, and the user changes or clears it with `PATCH /v2/account`.
- **Deleting an account is soft.** A deleted account cannot sign in, its grants and subscriptions are revoked, mail for it is dropped, and its data stays.
  - `POST /v2/admin/accounts/{name}/purge` removes all of its data and files.
  - Its name stays taken until it is purged.

### Profile and avatar

- **`GET /v2/account` answers `{ id, name, displayName, email, image }`**, the profile Metis's OAuth drivers read right after sign-in; `email` is the account's `name@domain`.
- **Every account has a generated avatar**, an SVG the gateway draws from the account's name.
- **An uploaded avatar is a small square WebP, stored in the gateway's database**, so every gateway accepts uploads and the route is required.
  - The gateway reads only the WebP header to check the format and size, and never encodes an image; Rust's `image` crate encodes WebP lossless only.
  - Metis shrinks the picked image before sending it, as it does workspace logos.
- **`image` is a data URL**: the uploaded WebP, otherwise the generated SVG. Metis shows the stored string in the browser, where no token is sent.

### Subscriptions and notifications

- **Subscriptions are served for every served resource**, and a client manages them with its client token.
- **`POST /v2/subscriptions { account, resource, scope, url }` subscribes to changes in one scope of one account's resource.** `account` is the id `/v2/account` answers.
  - For mail, `scope` is a folder; for drive, a folder's id, or `null` for the root; calendar and contacts take no scope.
  - The client's push flag is on, the client holds a live grant for the account covering that resource, and `url` is `https` on the client's authorised domain, or the gateway refuses it.
- **A subscription expires; `PATCH /v2/subscriptions/{id}` renews it for another period.** An expired one receives nothing, checked when a change happens.
- **A subscription ends with the access behind it**: revoking a grant ends the client's subscriptions for that account, and deleting the client or the account ends all of theirs.
- **A notification is `{ "subscription", "account", "resource", "changes", "missedSince" }`, sent to the subscription's URL.**
  - `changes` holds the change items one request made in that scope, up to 100 a notification; nothing waits to fill a batch, because Lambda and the Worker cannot hold a batch across requests.
- **A change item says what changed and where**: `{ id, kind, at }`, where `kind` is `created`, `updated` or `deleted`, plus the item's location.
  - A message's change carries `folder` and `previousFolder`; a drive entry's change carries `parent` and `previousParent`, where `null` is the root. A deletion carries its last location.
  - The previous location equals the current one unless the change moved the item, so a move is told apart without a third state.
  - Metis watches one mail folder or one drive folder per workflow, so it filters changes by location, deletions and moves out of the folder included.
- **Every notification is signed with the gateway's Ed25519 key**: `Metis-Push-Key` names the key, `Metis-Push-Timestamp` carries Unix seconds, and `Metis-Push-Signature: ed25519=<base64 signature of "<timestamp>.<body>">`.
  - The private key comes from the gateway's environment, so a leaked database cannot forge a notification.
  - The gateway publishes its public keys at `/.well-known/jwks.json`, listed as `jwks_uri` in its OAuth metadata, and the receiver checks the timestamp within 300 seconds.
  - A key is rotated by publishing the new one next to the old, so no client changes, and nothing secret is stored per client.
- **A notification follows no redirects, times out after 5 seconds, and never reads the response body.**
- **A failed notification sets the subscription's failing time; the next delivered one carries it as `missedSince` and clears it; a `410` ends the subscription.**
- **Each resource has `GET /v2/<resource>/changes?since=`**, the catch-up listing a client reads after `missedSince`.
- **A gateway keeps changes for a minimum period, and a `since` older than what it keeps answers `410`.** Metis then treats its cursor as expired and reads the whole listing again.

### Drive

- **Drive ids are opaque and survive renames and moves.**
- **A copy is a new entry pointing at the same stored file**, so no bytes move and a stored file is deleted only when no entry points at it.
- **Each file transfer answers either links the browser uses or `relay`, where Metis moves the bytes through its own server.** Which one is the drive implementation's choice.
- **`GET /v2/drive/entries/{id}/download` answers `{ "kind": "link", "url", "expiresAt" }` or `{ "kind": "relay" }`.** With `relay`, Metis streams `GET /v2/drive/entries/{id}/content` through its server.
- **An upload's target is `single`, `parts` or `relay`.**
  - `single` is one PUT: `{ url, headers, expiresAt }`. A drive answers it whenever one PUT fits its storage, and `parts` with one link per part beyond that.
  - `relay` gives a part size and count; Metis's server sends each part to `PUT /v2/drive/uploads/{id}/parts/{n}` with the account's token.
  - Lambda takes at most 6 MB per request and a Worker request at most 100 MB, so relay parts stay under those sizes; S3 takes one PUT of up to 5 GiB.
- **A link works without a token**, because the browser never holds the gateway's token; a relay route takes the account's token, so only Metis's server uses it.

### Contacts

- **A contact carries `department`, and each of its emails, phones and URLs carries `primary`**, so a contact edited in Metis keeps them.
- **A contact carries an `etag`; `PUT` and `DELETE` on it need `If-Match` with that value, and a mismatch answers `412`**, so two edits never overwrite each other.
  - `If-Match: *` matches whatever version is stored, as HTTP defines it (RFC 9110).

### Calendar

- **A repeating event is listed occurrence by occurrence**: each occurrence has its own id and carries `series: { id, originalStart }`.
- **An occurrence's id changes, deletes or answers that occurrence only, and the series id does so for every occurrence**, as Google Calendar does.
- **An event's meeting details are `conference: { url, name, meetingId, passcode, phones: [{ number, label, pin }] }` or `null`.** A client that has them sets them on create or patch, and the gateway stores them as given.

### Spec and versioning

- **The path is the version**: any gateway speaking `/v2` works with any Metis release speaking `/v2`, and neither names the other's version.
- **`ApiDoc` in `api` lists every route and schema, and the `openapi` binary writes it to the committed `spec/openapi.json`.** It is plain `utoipa`: `#[utoipa::path]` on each handler and one `#[derive(OpenApi)]` list.
  - A test fails when the committed file differs from `ApiDoc`'s output.
  - Another test lists every route and checks that each is both in the spec and served by the router, because `ApiDoc` and the router are separate lists.
- **A breaking change inside `/v2` fails CI** (`oasdiff breaking` against the last release tag); it belongs in a new path version.
- **The Metis repo keeps a byte-identical copy of the spec, pinned to a tag of this repository**, and its CI fails when the copy differs from the spec at that tag. Moving the pin is the only way the copy changes.
- **A path version is deprecated in one Metis release and removed in the next semver-breaking one**: the next major, or the next minor while Metis is 0.x. `/v1` follows this rule, frozen in the Metis repo.

## How it works

- **Connecting a gateway to Metis.**
  1. The operator creates Metis's client with the admin key, through the `metis` CLI or by hand, and puts the endpoint, client id and secret in the gateway's server entry.
  2. Once Metis has its domain, the CLI or the operator sets the client's domain, redirect URI and push flag.
  3. Metis takes a client token and reads `/v2/capabilities` to offer the resources the gateway serves.
  4. The user signs in and consents on the gateway's page, Metis exchanges the code for tokens and reads `/v2/account` for the profile.
  5. For each folder or resource a workflow watches, Metis subscribes with its client token and renews the subscription before it expires.
  6. Metis calls each resource's routes with the account's token, and after a notification carrying `missedSince` it reads that resource's `changes?since=`.
- **Setting up and recovering a password.**
  1. The admin creates the account either with a first password, handing the user the password and the recovery codes the response returns, or without one, asking for a link to `/account/password?token=link_…`.
  2. With a link, the user types the account name and a new password, and keeps the recovery codes the page shows.
  3. A user who forgets the password, or wants to change it, opens `/account/password` and enters a recovery code, or asks the admin for a new link.
- **Admin routes** take the admin key:

| Route                                   | Does                                                                          |
| --------------------------------------- | ----------------------------------------------------------------------------- |
| `POST /v2/admin/clients`                | `{ name }` → `{ clientId, clientSecret }`                                     |
| `PATCH /v2/admin/clients/{id}`          | `{ domain, redirectUri, push }`                                               |
| `GET /v2/admin/clients`                 | lists clients with their domain, redirect URI and push flag, without secrets |
| `DELETE /v2/admin/clients/{id}`         | removes a client, revokes its grants and ends its subscriptions               |
| `POST /v2/admin/accounts`               | `{ name, displayName?, password? }` → `{ id, name, recoveryCodes? }`, codes when a password is set |
| `GET /v2/admin/accounts`                | lists accounts with their display names and whether they are deleted          |
| `POST /v2/admin/accounts/{name}/link`   | → `{ url, expiresAt }`, a one-time link to `/account/password?token=link_…`   |
| `DELETE /v2/admin/accounts/{name}`      | soft-deletes an account                                                       |
| `POST /v2/admin/accounts/{name}/purge`  | removes a deleted account's data and files                                    |

- **Account routes** take the account's access token:

| Route                         | Does                                                          |
| ----------------------------- | ------------------------------------------------------------- |
| `GET /v2/account`             | `{ id, name, displayName, email, image }`                     |
| `PATCH /v2/account`           | `{ displayName }`; `null` clears it                           |
| `PUT /v2/account/avatar`      | a WebP; replaces the generated one                            |
| `DELETE /v2/account/avatar`   | goes back to the generated avatar                             |

- **Client routes** take a client token:

| Route                               | Does                                                          |
| ----------------------------------- | ------------------------------------------------------------- |
| `GET /v2/capabilities`              | `{ domain, resources }`                                       |
| `POST /v2/subscriptions`            | `{ account, resource, scope, url }` → `{ id, expiresAt }`     |
| `GET /v2/subscriptions`             | lists the client's subscriptions                              |
| `PATCH /v2/subscriptions/{id}`      | renews it → `{ expiresAt }`                                   |
| `DELETE /v2/subscriptions/{id}`     | ends it                                                       |

- **OAuth routes** take the client's id and secret, in an `Authorization: Basic` header or as `client_id` and `client_secret` form fields:

| Route                 | Does                                                                         |
| --------------------- | ---------------------------------------------------------------------------- |
| `POST /oauth/token`   | exchanges a code or a refresh token for tokens, or gives a client token      |
| `POST /oauth/revoke`  | revokes a token                                                              |

- **Public routes**: `GET /v2/health`, `GET /.well-known/oauth-authorization-server`, `GET /.well-known/jwks.json`, and the pages `GET /oauth/authorize` and `GET /account/password`.
- **Mail** (`/v2/mail`):

| Route                                          | Does                                                                     |
| ---------------------------------------------- | ------------------------------------------------------------------------ |
| `GET /v2/mail/messages?folder&cursor&limit`    | lists a folder                                                           |
| `GET /v2/mail/messages/ids?folder&cursor`      | a folder's ids                                                           |
| `GET /v2/mail/messages/{id}`                   | one message, with unsubscribe info and delivery status where reported   |
| `PATCH /v2/mail/messages/{id}`                 | `{ read?, starred?, folder? }`; archive, restore and trash are moves     |
| `POST /v2/mail/messages/batch`                 | `{ ids, update: { read, starred, folder } }`                             |
| `DELETE /v2/mail/messages/{id}`                | moves to trash, or deletes for good from trash                           |
| `POST /v2/mail/messages/delete`                | `{ ids }`, each like `DELETE`                                            |
| `POST /v2/mail/messages/{id}/restore`          | back to the folder it left, or the inbox → `{ folder }`                  |
| `GET /v2/mail/messages/{id}/raw`               | the raw message                                                          |
| `GET /v2/mail/messages/{id}/headers?name=`     | named headers                                                            |
| `GET /v2/mail/messages/{id}/attachments/{aid}` | one attachment                                                           |
| `GET /v2/mail/threads?folder&cursor`           | lists threads                                                            |
| `GET /v2/mail/threads/{id}`                    | one thread                                                               |
| `POST /v2/mail/search`                         | search query                                                             |
| `POST /v2/mail/drafts`                         | creates a draft                                                          |
| `PUT /v2/mail/drafts/{id}`                     | replaces a draft                                                         |
| `DELETE /v2/mail/drafts/{id}`                  | moves a draft to Trash                                                   |
| `POST /v2/mail/drafts/{id}/send`               | sends a draft, which moves to Sent                                       |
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
| `GET /v2/drive/entries/{id}/download`   | `{ kind: "link", url, expiresAt }` or `{ kind: "relay" }`              |
| `GET /v2/drive/entries/{id}/content`    | streams the file through the gateway                                   |
| `POST /v2/drive/uploads`                | `{ parent, name, size, contentType }` → a `single`, `parts` or `relay` target |
| `PUT /v2/drive/uploads/{id}/parts/{n}`  | one part, when the target is `relay`                                   |
| `POST /v2/drive/uploads/{id}/complete`  | finishes the upload → the new entry                                    |
| `POST /v2/drive/search`                 | search query                                                           |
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
| `POST /v2/calendar/search`                   | search query in a range       |
| `GET /v2/calendar/changes?since=`            | catch-up listing              |

- **Contacts** (`/v2/contacts`):

| Route                                  | Does                                 |
| -------------------------------------- | ------------------------------------ |
| `GET /v2/contacts/cards?cursor`        | lists contacts                       |
| `POST /v2/contacts/cards`              | creates a contact                    |
| `GET /v2/contacts/cards/{id}`          | one contact                          |
| `PUT /v2/contacts/cards/{id}`          | replaces a contact; needs `If-Match` |
| `DELETE /v2/contacts/cards/{id}`       | deletes a contact; needs `If-Match`  |
| `POST /v2/contacts/lookup`             | `{ emails }` → matching contacts     |
| `GET /v2/contacts/groups`              | lists groups                         |
| `POST /v2/contacts/search`             | search query                         |
| `GET /v2/contacts/changes?since=`      | catch-up listing                     |

## Deliberate limits

- **A gateway that cannot serve every route of a resource cannot offer that resource.**
- **An account holds one calendar and one address book.** A second calendar or address book is a second account.
- **Accounts exist only when the admin creates them.**
- **A gateway never creates a meeting room**, so a request to create one, such as Metis's `addMeeting`, is not served. Meeting details a client already has are stored like any other field.
- **A message page carries no total count**, because counting on every list costs a query the list does not need.
- **Changes are recorded by the gateway as it makes them**, so an edit made outside the gateway, such as to a store's files by hand, reaches no change feed or notification.
- **Restore reads a message's last move from the changes kept**, so a message moved longer ago than they reach goes back to the inbox.
- **`/account/password` is the only page that changes a password.** A user changes a password, known or forgotten, by spending a recovery code on it or with a new link from the admin.
- **A client token never reads account data.** Reading or changing mail, drive, calendar or contacts always takes that account's own token, so a client secret alone opens no account.
- **Nothing runs on a timer.** Expiry is checked when a link, code, token or subscription is used, expired rows stay stored, and a deleted account keeps its data until the admin purges it.
