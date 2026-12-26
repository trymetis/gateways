# Gateway contract

The `/v2` HTTP contract every gateway in this repository serves: resources and accounts, discovery, clients and sign-in, password recovery, the profile and avatar, search, each resource's rules, subscriptions and notifications, errors, and how the spec is published and versioned. The routes themselves are in `spec/openapi.json`.
Paths are relative to the repository root.
Workspace rules are in [AGENTS.md](../AGENTS.md), the crates in [architecture.md](architecture.md).

## Code map

| Concern                         | Where                                                        |
| ------------------------------- | ------------------------------------------------------------ |
| The traits and their types      | `crates/contract`                                            |
| Reading arriving mail           | `crates/contract/src/mail/parse.rs` → `parse_mail`           |
| Invitations                     | `crates/api/src/calendar/invite.rs` → `Host` sends, `arrival.rs` → `receive` reads, `import.rs` → `import_event` takes a file |
| Reading a search query          | `crates/contract/src/search.rs` → `parse_search`, `SearchRules` |
| Routes, wire types, OAuth, pages, `ApiDoc` | `crates/api` → `build_router`, `ApiDoc`         |
| The routes                      | `spec/openapi.json`                                          |
| Writing the spec                | `crates/api/src/bin/openapi.rs` → `spec/openapi.json`        |
| Releasing the spec              | `.github/workflows/spec.yml`, `.github/scripts/spec-check.sh`, `spec-package.sh` |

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
- **Addresses compare in any letter case, the part before the `@` included**, in a contact lookup and an attendee's answer; an address is answered as it was written.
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
| `412`  | an `If-Match` that does not match the item's `etag`                        |
| `413`  | the body or the file is too large                                          |
| `429`  | sign-in or `/account/password` is throttled after failed attempts          |
| `502`  | the mail provider refused the message                                      |
| `503`  | the gateway's storage or its mail provider cannot be reached               |

### Mail

- **`GATEWAY_EMPTY_TRASH_DAYS` deletes for good, once a day, what has been in Trash, Spam or the drive's trash longer than that many days**; without it nothing is deleted by itself.
  - The days count from when a message or entry was put there, not from its date, and moving it out and back starts them again.
  - It deletes as a client would: a received or sent message leaves its marker in the conversation, and the change log records it as `deleted`.
  - A deleted account is left alone, because its data stays until it is purged.
- **`DELETE` on a message moves it to trash, or deletes it for good when it is already in trash.** `POST /v2/mail/messages/delete` does the same for many ids in one call.
- **A call for many messages, `messages/batch` or `messages/delete`, changes the ones that exist and answers `200` with `{ "missing": [ids] }`**, the ids that do not; a call for one message that does not exist answers `404`.
- **`POST /v2/mail/messages/{id}/restore` moves a message in Trash back to the folder it left, and any other message to the inbox**, and answers the folder, because only the gateway knows where the message was.
  - Metis uses it as "move to inbox" for an archived or spam message too.
- **`GET /v2/mail/messages/ids?folder` lists a folder's ids with no summaries**, in large pages, so emptying a folder takes few calls.
- **`POST /v2/mail/messages/lookup { ids }` answers the messages with those ids as the folder list shows them**, newest first and from any folder, for up to as many ids as the other calls for many messages; an id no message has is left out.
- **`GET /v2/mail/unread?folder` answers `{ "unread": 12 }`, the unread messages in one folder**, counted by message and not by conversation.
- **A draft carries its reply headers as text: `inReplyTo`, a Message-ID, and `references`, a list of them.** The gateway writes them into the message as they are.
  - Metis's composer holds the headers of the message it replies to, and not always the gateway's id for it.
- **A message is sent from the account's address, as `Display Name <name@domain>` when the account has a display name and as the bare address when it has none.**
- **A send, of a draft or a new message, needs a recipient in `to`, `cc` or `bcc`**; without one it answers `400`.
- **A message the provider delivered but whose Sent copy could not be stored answers `200` with `{ "id": null }`**, because an error there makes the client send it again.
- **Mail arrives only for accounts that exist**; a recipient with no account is dropped, because some providers deliver every address on the domain.
  - Mail to `name+anything@domain` arrives for `name`, and the message keeps the address it was sent to. An account name cannot hold a `+`, so a tag never reaches another account.
- **A received message's `deliveredTo` lists the account's addresses the provider delivered it to**, which its headers leave out for a Bcc or a mailing list; the search tag `deliveredto` matches it.
  - The same message delivered again to another of the account's addresses adds that address and stores nothing else.
- **The same message arriving twice is stored once per account**, matched against received messages by its Message-ID and by the provider's own id where it has one.
  - The Sent copy is not a received message, so mail to oneself is in Sent and in Inbox.
- **An unreadable header never drops a message**: `parse_mail` refuses only what is not a message at all.
  - A list leaves out the addresses and ids that do not read, control characters in a text become spaces, and an unreadable date is answered as the arrival time.
  - The sender is the first readable `From`, else `Sender`, else `unknown@sender.invalid`.
- **A provider's spam or virus verdict files the message in Spam.**
- **Bodies are decoded once, when the message arrives, and each is cut to a maximum length.**
- **A snippet is the start of the HTML's visible text**, read from the opening of its body with invisible filler characters dropped, and of the plain text only when the HTML has none.
- **A thread is keyed by the first Message-ID in `References`, else in `In-Reply-To`, else the message's own.**
- **A conversation in `GET /v2/mail/threads` leaves the messages in Trash and Spam out of its count, unread state and preview**; listing the conversations of Trash or Spam counts only that folder's messages.
  - `GET /v2/mail/threads/{id}` answers every message of the conversation, each with its folder.
  - Its `deleted` holds one `{ date, deletedAt }` for each message deleted for good, oldest first: the message's own date and when it was deleted, with no sender, subject or text. Metis merges neighbours into one line.
  - A draft leaves none, because nothing was sent.
  - The markers go when the conversation has no message left, and with the account's purge.
- **A delivery event that is older than the stored one is ignored, and one that arrives before the Sent copy is stored is kept and applied when it is**, because providers report events out of order and sometimes before the send returns.
- **Sending a draft moves it to Sent under the same id, and deleting a draft moves it to Trash.**

### Discovery

- **`GET /v2/health` is public and answers `{ "ok": true }`**, with no domain and no resources, so it reveals nothing to an uptime check.
- **`GET /v2/capabilities` takes only a client token** and answers `{ "domain", "resources" }`; a resource not listed is not served.
  - A client reads it before any user signs in, to offer the resources the gateway serves; an account token and the admin key are refused.
  - Metis compares `domain` with its server entry.
- **`GET /v2/admin/status` answers which gateway runs, its version, its domain and its resources**, for the admin alone, so nobody else learns which release to attack.
- **The OAuth metadata at `/.well-known/oauth-authorization-server` lists every scope in `scopes_supported`**: one per resource, named after it, and `subscriptions` for the client token.

### Clients

- **A client is a name, an authorised domain, one redirect URI and a push flag.**
  - `POST /v2/admin/clients { name }` creates it and answers its id and secret; the secret is shown once and stored as a sha256 hash.
  - `PATCH /v2/admin/clients/{id}` sets or changes the domain, the redirect URI and the push flag, because Metis's own domain is often set after the gateway is added.
- **The redirect URI is on the client's authorised domain**, `https`, or plain `http` only when that domain is `localhost`, `127.0.0.1` or `[::1]`, with no credentials and no fragment.
- **Sign-in for a client is refused until its redirect URI is set.**
- **The push flag decides whether the client may create subscriptions.**
- **Metis keeps each gateway's client id and secret in that gateway's entry in `METIS_GATEWAY_OAUTH_SERVERS`, next to its endpoint**, because each gateway is its own OAuth server. The `metis` CLI writes them, or the operator does by hand.

### Sign-in

- **The gateway is an OAuth authorization server.** It serves the authorization code grant, the client credentials grant, refresh, revocation and the metadata document.
- **A gateway is served at the root of its address**, because its pages post to `/oauth/authorize` and `/account/password`, so `GatewayUrl` (`crates/contract/src/web.rs`) refuses an address with a path.
  - It is `https`, or plain `http` on `localhost`, `127.0.0.1`, `[::1]` and any name ending in `.localhost`.
- **One authorization code grant is one account for one client.** Its access tokens are short-lived and come with a refresh token that never expires.
- **Authorizing again for a client that holds a grant for the account adds the newly requested scopes to that grant**, which keeps its id, its tokens and its subscriptions.
  - Metis asks only for the scopes of the resources being connected, so adding drive after mail is a second authorization.
  - Consent is skipped when the grant already holds every requested scope.
  - `prompt=select_account` on `/oauth/authorize` then shows a page to continue as the signed-in account or use another, so a person can connect a second one; any other `prompt` is ignored.
- **`/oauth/authorize` requires `state`**, the client's value tied to its user's session, so a code stolen from one sign-in cannot be planted in another.
- **Access and refresh tokens are opaque random strings stored as sha256 hashes**, so revoking one deletes a row and no signing key exists.
- **Every token and secret starts with a prefix naming its kind**: `mga_` access, `mgr_` refresh, `mgc_` client token, `mgo_` sign-in code, `mgs_` client secret, `mgk_` admin key, `mgl_` calendar link and `link_` password link token.
  - A leaked one is recognisable, and a token of the wrong kind is refused before any lookup.
- **A refresh token is replaced on every use.** For a short grace period after that, the replaced token answers with the same new pair, so two workers refreshing at once both succeed; after it, using it again revokes the whole grant.
  - The gateway derives each new pair from the old refresh token with its token key, a secret from its environment, so it can answer the same pair again while storing only hashes.
- **`POST /oauth/revoke` with an access or refresh token ends the client's whole access to the account**: the grant, all its tokens and the client's subscriptions for that account, as Google does, so a client that disconnects makes one call.
  - A client that connected one account for several of its users holds one grant for all of them, so it revokes only when the last one disconnects.
  - A client token ends alone. A token of another client is refused with `invalid_grant`, and one nobody was given answers `200`, as RFC 7009 asks.
- **The client credentials grant gives a short-lived token that stands for the client, with the `subscriptions` scope only.** It manages the client's subscriptions and reads capabilities, and every account and resource route refuses it.
- **The gateway serves two pages, rendered on the server with no JavaScript framework**, served the same way on the Worker, Lambda and the container.
  - `GET /oauth/authorize`: the user signs in with the account name and password, then consents on a step naming the client and the requested scopes, with Allow and Deny.
  - A user signed in on the gateway within the sign-in cookie's lifetime goes straight to consent; the page offers another account.
  - `GET /account/password?token=`: the user sets a new password with the account name, a token and the new password; `token` prefills the token field.
- **The pages' fonts, Inter and JetBrains Mono under the SIL Open Font Licence, are served from `GET /fonts/{file}`**, each file named with a hash of its content and cached for a year, so the pages load nothing from another site.
- **`/account/password` takes either a one-time link token from the admin or a recovery code, and tells them apart by format.**
  - A link token is `link_` and random bytes in base64url; it belongs to one account, expires, and works once.
  - A recovery code is Crockford base32 with no separators, and works once. It reads in either case and maps `O` to `0` and `I` and `L` to `1`, so a code copied by eye still works.
  - The account name is always typed, because a recovery code means nothing without its account and a leaked link is useless without the name.
- **Each time a password is set, a new set of recovery codes is shown once and the old set stops working.** The gateway stores only their sha256 hashes.
  - Every other unused link of the account stops working too; connected apps keep their access.
  - `/account/password` has an unticked box, "Sign out of all connected apps", which revokes every grant of the account and ends its subscriptions once the password is set.
  - When that revoking fails, the page still shows the new codes, because they are shown once, and says to set the password again with one of them.
  - A first password set by the admin returns the codes in the create response, for the admin to hand over with the password.
  - A password set on `/account/password` shows them on the page.
- **A sign-in sets a signed cookie holding the account and an expiry, and the signature covers the account's credential stamp**, so setting a password or deleting the account ends every sign-in at once.
  - The consent page's signed field covers the stamp too, so a page opened before a new password connects no app after it.
- **Only registered clients reach the sign-in page.** An unknown client id, or a redirect URI other than the client's, is refused before the page renders.
- **The admin key is a static secret, not an OAuth token.** The gateway's environment holds only its sha256 hash, so a leaked environment does not give the key.
  - It manages clients and accounts, and every other route refuses it.

### Accounts

- **Each gateway keeps its own accounts, created by the admin, who may set the first password and never changes it afterwards.**
- **An account name is lowercase letters, digits, dots, hyphens and underscores**, starting and ending with a letter or digit, so `name@domain` is always a valid address.
- **A password's minimum length is the one NIST SP 800-63B sets for a password that is the only factor.**
- **A display name is optional and one line.** The user changes or clears it with `PATCH /v2/account`, and the admin with `PATCH /v2/admin/accounts/{name}`.
- **Deleting an account is soft.** A deleted account cannot sign in, its grants and subscriptions are revoked, mail for it is dropped, and its data stays.
  - `POST /v2/admin/accounts/{name}/purge` removes all of its data and files.
  - Its name stays taken until it is purged.
  - `POST /v2/admin/accounts/{name}/restore` undoes the delete: the account signs in with the password it had and has its data, and its apps connect again. Mail dropped meanwhile is not recovered.
- **The admin can sign an account out of every app, forget its failed sign-ins and read the bytes its mail and drive take**, with `sign-out`, `unlock` and `usage` under `/v2/admin/accounts/{name}`.
  - Mail counts each raw message whole, and drive counts each stored file once, as its quota does. A resource the gateway does not serve is `null`.

### Profile and avatar

- **`GET /v2/account` answers `{ id, name, displayName, email, image }`**, the profile Metis's OAuth drivers read right after sign-in; `email` is the account's `name@domain`.
- **Every account has a generated avatar**, an SVG the gateway draws from the account's name.
- **An uploaded avatar is a small square WebP, stored in the gateway's database**, so every gateway accepts uploads and the route is required.
  - The user sets and removes it at `/v2/account/avatar`, and the admin at `/v2/admin/accounts/{name}/avatar`, under the same limits.
  - The gateway reads only the WebP header to check the format and size, and never encodes an image; Rust's `image` crate encodes WebP lossless only.
  - Metis shrinks the picked image before sending it, as it does workspace logos, and the `metis-gateway` command makes one from any image ([cli.md](cli.md)).
- **`image` is a data URL**: the uploaded WebP, otherwise the generated SVG. Metis shows the stored string in the browser, where no token is sent.

### Subscriptions and notifications

- **Subscriptions are served for every served resource**, and a client manages them with its client token.
- **`POST /v2/subscriptions { account, resource, scope, url }` subscribes to changes in one scope of one account's resource.** `account` is the id `/v2/account` answers.
  - For mail, `scope` is a folder; for drive, a folder's id, or `null` for the root; for calendar, a group's slug, or `null` for the whole calendar; contacts take no scope.
  - The client's push flag is on, the client holds a live grant for the account covering that resource, and `url` is `https` on the client's authorised domain, or the gateway refuses it.
- **A subscription expires; `PATCH /v2/subscriptions/{id}` renews it for another period.** An expired one receives nothing, checked when a change happens.
- **A subscription ends with the access behind it**: revoking a grant ends the client's subscriptions for that account, and deleting the client or the account ends all of theirs.
  - A notification is sent only while the client still holds a grant covering its resource; otherwise the subscription ends unsent, because a grant revoked by refresh-token reuse names no account to end subscriptions by.
- **A notification is `{ "subscription", "account", "resource", "changes", "missedSince" }`, sent to the subscription's URL.**
  - `changes` holds the change items one request made in that scope, up to 100 a notification; nothing waits to fill a batch, because Lambda and the Worker cannot hold a batch across requests.
- **A change item says what changed and where**: `{ id, kind, at }`, where `kind` is `created`, `updated` or `deleted`, plus the item's location.
  - A message's change carries `folder` and `previousFolder`; a drive entry's change carries `parent` and `previousParent`, where `null` is the root; an event's change carries `group` and `previousGroup`. A deletion carries its last location.
  - The previous location equals the current one unless the change moved the item, so a move is told apart without a third state.
  - Metis watches one mail folder or one drive folder per workflow, so it filters changes by location, deletions and moves out of the folder included.
- **Every notification is signed with the gateway's Ed25519 key**: `Metis-Push-Key` names the key, `Metis-Push-Timestamp` carries Unix seconds, and `Metis-Push-Signature: ed25519=<base64 signature of "<timestamp>.<body>">`.
  - The private key comes from the gateway's environment, so a leaked database cannot forge a notification.
  - The gateway publishes its public keys at `/.well-known/jwks.json`, listed as `jwks_uri` in its OAuth metadata, and the receiver checks the timestamp within 300 seconds.
  - A key is rotated by publishing the new one next to the old, so no client changes, and nothing secret is stored per client.
- **A notification follows no redirects, times out after 5 seconds, and never reads the response body.**
- **A failed notification sets the subscription's failing time to its first change's time; the next delivered one carries it as `missedSince` and clears it; a `410` ends the subscription.**
  - The earliest failing time stands until a delivered notification has carried it, so a delivery that overlaps a failure clears nothing.
- **Each resource has `GET /v2/<resource>/changes?since=`**, the catch-up listing a client reads after `missedSince`.
- **A gateway keeps every change, so any `since` lists every change after it.**

### Drive

- **Drive ids are opaque and survive renames and moves.**
- **A folder holds a name once, so two entries in a list are never alike.** Creating, renaming, moving or copying onto a taken name answers `409`.
  - An upload and a restore take the next free name instead, `log (1).txt`, and answer it: refusing would come after all the bytes were sent, or leave the entry stuck in the trash.
- **`POST /v2/drive/entries/{id}/trash` moves an entry to the trash with all it holds, and `DELETE` on an entry deletes it for good**, wherever it is. They are two requests, so repeating one never deletes a file that was only to be put away.
  - Trashing an entry that is in the trash, or restoring one that is not, answers it unchanged and records no change.
  - `GET /v2/drive/trash` lists what was trashed, newest first, a folder as one entry; `parent` lists what a trashed folder holds. `DELETE /v2/drive/trash` deletes all of it for good.
  - An entry in the trash carries `trashedAt` and leaves listings, search and its name free. Its bytes count as used and it still downloads, but changing it, copying it or adding to it answers `409`.
  - Trashing a folder ends the uploads into it.
- **`POST /v2/drive/entries/{id}/restore` puts an entry back in the folder it left, wherever that folder is by then.** Its body is optional: `name` and `parent` ask for another place.
  - When that folder is gone or in the trash, the entry goes to the same path, and the folders missing from it are made again, as SharePoint does.
  - One entry of a trashed folder can be restored or deleted alone.
- **The change log records a trashed entry as `deleted` and a restored one as `created`, with every folder made for it.** Deleting it from the trash is recorded nowhere, because it left its folder before.
- **A copy is a new entry pointing at the same stored file**, so no bytes move and a stored file is deleted only when no entry points at it.
- **Each file transfer answers either links the browser uses or `relay`, where Metis moves the bytes through its own server.** Which one is the drive implementation's choice.
- **`GET /v2/drive/entries/{id}/download` answers `{ "kind": "link", "url", "expiresAt" }` or `{ "kind": "relay" }`.** With `relay`, Metis streams `GET /v2/drive/entries/{id}/content` through its server.
- **`GET /v2/drive/quota` answers the bytes used and `total`, the limit `DRIVE_MAX_BYTES` sets for every account's drive**, or `null` without one.
  - Every stored file counts once, the trash included and its copies not; mail does not count.
  - An upload that would pass the limit answers `413` when it starts and again when it completes, because others may have finished in between. One refused at completion stays open, so it completes once there is room.
- **An upload's target is `single`, `parts` or `relay`.**
  - `single` is one PUT: `{ url, headers, expiresAt }`. A drive answers it whenever one PUT fits its storage, and `parts` with one link per part beyond that.
  - `POST /v2/drive/uploads/{id}/complete` takes every part's number and ETag, and an empty `parts` for `single`, which has none; the gateway then checks that the file arrived with the declared size and answers `409` when it did not.
  - A part whose size differs from the declared one answers `400`, and a part over the size limit `413`.
  - Trashing or deleting a folder ends the uploads into it, which then answer `404`.
  - `relay` gives a part size and count; Metis's server sends each part to `PUT /v2/drive/uploads/{id}/parts/{n}` with the account's token.
  - Lambda takes at most 6 MB per request and a Worker request at most 100 MB, so relay parts stay under those sizes; S3 takes one PUT of up to 5 GiB.
- **A bucket the browser reaches by link needs a CORS rule for Metis's origin**: the methods `GET` and `PUT`, the request header `content-type`, and `ETag` exposed.
  - Without `PUT` no upload starts, without `ETag` one in parts cannot complete, and without `GET` Metis cannot preview a file. No gateway sets the rule or checks it; `metis-gateway add --app` does ([cli.md](cli.md)).
- **A link works without a token**, because the browser never holds the gateway's token; a relay route takes the account's token, so only Metis's server uses it.

### Contacts

- **A contact carries `department`, and each of its emails, phones and URLs carries `primary`**, so a contact edited in Metis keeps them.
- **A contact carries an `etag`; `PUT` and `DELETE` on it need `If-Match` with that value, and a mismatch answers `412`**, so two edits never overwrite each other.
  - The `etag` is the quoted entity tag the `ETag` header carries, so a client sends it as it reads it.
  - `If-Match: *` matches whatever version is stored, as HTTP defines it (RFC 9110).
- **A group is an id and a name no other group of the account has; a contact lists its groups' ids, and changing them is a `PUT` on the contact.**
  - Deleting a group keeps its contacts. Each one loses the id, gets a new `etag` and is in the change log as updated; renaming a group changes no contact.
- **`GET /v2/contacts/export` answers every contact in one vCard 3.0 file**, with group names as `CATEGORIES`. A label that is one plain word is the value's `TYPE`; any other is an `X-ABLabel`, the way Apple's contacts write a custom label.

### Calendar

- **A repeating event is listed occurrence by occurrence**: each occurrence has its own id and carries `series: { id, originalStart }`.
- **An occurrence's id changes, deletes or answers that occurrence only, and the series id does so for every occurrence**, as Google Calendar does.
  - An occurrence changed on its own keeps the answers given to its series, and a search matches it by its own title and time only.
  - Deleting it, by the occurrence's id or its own, leaves neither it nor the original.
- **An event ends no earlier than it starts, and both are days or both are times**; anything else answers `400` and stores nothing.
- **An account has one calendar, and every event in it has one group, its label**; `/v2/calendar/groups` lists, creates, changes and deletes them.
  - `primary` is the group of an event that names none. It is always listed first and nobody creates it; it can be renamed and coloured but not deleted.
  - A group is a `slug`, a `name` and an optional `color`, `#rrggbb`; a client picks its own color where there is none.
  - The gateway makes the slug from the name when the group is created, and it never changes after that. Two names that make one slug, such as `Family` and `family`, are one group, so the second answers `409`.
  - A listing and a search take `group`, a list of slugs, and cover the whole calendar without it. Metis hides the groups a user switches off, so it asks for the visible ones.
  - Deleting a group deletes no event: its events are in `primary` again, which the change log records.
  - An occurrence always has its series' group, so only the series moves, and its changed occurrences move with it.
- **The calendar and each of its groups, `primary` included, can have one private link**, `https://<gateway>/calendar/<secret>.ics`, that reads it without a token, so another calendar app can follow it.
  - `/v2/calendar/link` and `/v2/calendar/groups/{slug}/link` manage it: `GET` answers it or `null`, `POST` creates it, `PUT` gives it a new secret and `DELETE` removes it. The group list carries each group's `link`.
  - `POST` answers `409` where a link exists and leaves it as it is, so a repeated request never breaks one in use.
  - The address has no version, because other apps keep it for years.
  - The file holds every event of any age with its guests and their answers. It names no method, so an app that reads it asks no one to reply.
  - A reset or a deletion stops the old address at once; so does deleting the group or the account. A new password or a disconnected app does not, because the link works without either.
  - The secret is stored as it is: a stolen database already holds the events, and the client can show the link again.
- **An event's meeting details are `conference: { url, name, meetingId, passcode, phones: [{ number, label, pin }] }` or `null`.** A client that has them sets them on create or patch, and the gateway stores them as given.
- **On a gateway that serves mail, an account's own event with guests emails them, and no request asks for it**, as Google Calendar does for Metis.
  - The guests get an invitation when they are added, an update when what they see changes, and a cancellation when they are dropped or the event is cancelled or deleted. A change of group mails no one.
  - The email goes out before the change is stored, so a refused email leaves the calendar as it was and answers `502`.
  - A new time or repeat rule sets every guest's answer back to `needsAction`; any other change keeps the answers.
  - A guest added to or dropped from a series is added to or dropped from its changed occurrences too.
  - Each email is kept in Sent, so a bounce shows on it. One email takes at most 50 guests.
- **An event an account creates has the account as its `organizer`; an invited event has whoever sent the invitation.**
- **Answering or deleting an invited event emails its organizer**: the answer, or `declined` for a delete that no decline preceded. Any other change to it is the account's own copy only, and the organizer's next update replaces it.
- **An invitation that arrives outside Spam is added to `primary` unanswered, and its email stays in the inbox.** It carries a calendar file (`text/calendar`) with the method `REQUEST`; any other file is only an attachment.
  - A later update or cancellation counts only when it comes from the organizer's address and is newer than what is stored; an answer counts only from the guest it speaks for.
  - An update that moves nothing keeps the account's answer. A cancelled event stays, with the status `cancelled`.
  - No email changes an event the account organizes, other than a guest's answer.
- **`POST /v2/calendar/events/import` adds the event of a calendar file with its organizer, guests and UID, and emails nobody**; it answers the event and `added`, `updated` or `unchanged`.
  - The file has the method `REQUEST`, `PUBLISH` or none, and holds one event with its occurrences. A reply, a cancellation or a file that cannot be read whole answers `400`, because a client that sent it waits for an answer, where an email is just mail.
  - An event with no organizer, or organized by the account, becomes the account's own. One with guests and no organizer answers `400`, as iCalendar requires an organizer there and the account's next change would email people it never invited.
  - A known event changes only for a newer file naming the same organizer; a newer one naming another answers `409`, so a stranger's file cannot take a meeting over. The account's own event never changes.
  - `group` places a new event; a known one stays in its group.

### Spec and versioning

- **The path is the version**: any gateway speaking `/v2` works with any Metis release speaking `/v2`, and neither names the other's version.
- **`ApiDoc` in `api` lists every route and schema, and the `openapi` binary writes it to the committed `spec/openapi.json`.** It is plain `utoipa`: `#[utoipa::path]` on each handler and one `#[derive(OpenApi)]` list.
  - A test fails when the committed file differs from `ApiDoc`'s output.
  - An id, a name or another checked string is a plain `string` in the spec, because `crates/utoipa-config/src/lib.rs` → `write` lists it as an alias. `utoipa` reads the aliases from the `OUT_DIR` of the crate it derives in, so `contract` and `api` each call `write` in their build script.
  - A checked type missing from that list does not compile in a derived schema, as it implements no `ToSchema`.
  - A path parameter in `#[utoipa::path]` is written as `String`, because `utoipa` ignores the alias there and refers to a schema that does not exist. Tests fail on a reference without a schema and on a plain string or number with a schema of its own.
  - A field the gateway always answers is `required` even when it can be `null`, marked `schema(required)`, because a generated client otherwise cannot tell one change item from another. A type clients also send keeps such fields optional. A test finds one left out.
  - An operation id is unique across resources, so a handler whose name another resource shares names its own with the resource in front, such as `mail_search`; generators refuse a spec that repeats one.
  - Another test lists every route and checks that each is both in the spec and served by the router, because `ApiDoc` and the router are separate lists.
- **The spec has its own version, `SPEC_VERSION` in `crates/api/src/openapi.rs`, whose major number is the path version**; a breaking change belongs in a new path version.
- **Pushing a tag `spec-v<version>` releases the spec** (`.github/workflows/spec.yml`) once `spec-check.sh` passes: the tag's version is the spec's, and its major is the one in every versioned path.
  - A minor or patch version is compared with the spec release before it by `oasdiff breaking`, and a breaking change stops the release. A major one starts a new path, so it is compared with nothing.
  - A version ending in `-rc.N` is a pre-release: it is compared with nothing and nothing is compared with it.
  - A failed run leaves the tag without a release, so the tag can be moved to a fixed commit and pushed again.
  - The release also holds the test gateway, `metis-gateway-test-<arch>.tar.gz` for x86_64 and arm64 Linux, so a client is tested against a server of the same contract ([e2e.md](e2e.md)).
- **Metis takes the spec from the release's `gateway-spec.tgz`, an npm package published to no registry**, by the file's address in its `package.json`. Its lockfile holds the file's hash, so a replaced file fails the install, and moving to a new version is a change of address.
- **A path version is deprecated in one Metis release and removed in the next semver-breaking one.**

## How it works

- **Connecting a gateway to Metis.**
  1. The operator creates Metis's client with the admin key, through the `metis` CLI or by hand, and puts the endpoint, client id and secret in the gateway's entry in `METIS_GATEWAY_OAUTH_SERVERS`.
  2. Once Metis has its domain, the CLI or the operator sets the client's domain, redirect URI and push flag.
  3. Metis takes a client token and reads `/v2/capabilities` to offer the resources the gateway serves.
  4. The user signs in and consents on the gateway's page, Metis exchanges the code for tokens and reads `/v2/account` for the profile.
  5. For each folder or resource a workflow watches, Metis subscribes with its client token and renews the subscription before it expires.
  6. Metis calls each resource's routes with the account's token, and after a notification carrying `missedSince` it reads that resource's `changes?since=`.
- **Setting up and recovering a password.**
  1. The admin creates the account either with a first password, handing the user the password and the recovery codes the response returns, or without one, asking for a link to `/account/password?token=link_…`.
  2. With a link, the user types the account name and a new password, and keeps the recovery codes the page shows.
  3. A user who forgets the password, or wants to change it, opens `/account/password` and enters a recovery code, or asks the admin for a new link.
- **Routes and their credentials** are listed in `spec/openapi.json`, each with its security scheme:
  - the admin routes under `/v2/admin` take the admin key;
  - `/v2/account` and every resource route take the account's access token;
  - `/v2/capabilities` and `/v2/subscriptions` take a client token;
  - `/oauth/token` and `/oauth/revoke` take the client's id and secret, in an `Authorization: Basic` header or as `client_id` and `client_secret` form fields;
  - `/v2/health`, the OAuth metadata, the key set and the two pages are public, and a calendar link's address is its own credential.

## Deliberate limits

- **A gateway that cannot serve every route of a resource cannot offer that resource.**
- **An invitation's sender is known by the From address alone**; a forged one is stopped by the provider's spam verdict or not at all.
- **An invitation is left as mail when its time zone is unknown or it changes "this and all following" occurrences**, because neither can be placed on the calendar truthfully.
- **A failure to add an arriving invitation is logged, and its email is stored all the same**, because losing mail is worse than losing the event.
- **An account holds one calendar and one address book.** A second calendar or address book is a second account.
- **Accounts exist only when the admin creates them.**
- **A gateway never creates a meeting room**, so a request to create one, such as Metis's `addMeeting`, is not served. Meeting details a client already has are stored like any other field.
- **A message page carries no total count**, because counting on every list costs a query the list does not need.
- **Changes are recorded by the gateway as it makes them**, so an edit made outside the gateway, such as to a store's files by hand, reaches no change feed or notification.
- **`/account/password` is the only page that changes a password.** A user changes a password, known or forgotten, by spending a recovery code on it or with a new link from the admin.
- **A client token never reads account data.** Reading or changing mail, drive, calendar or contacts always takes that account's own token, so a client secret alone opens no account.
- **Only emptying old trash runs on a timer.** Expiry is checked when a link, code, token or subscription is used, expired rows stay stored, and a deleted account keeps its data until the admin purges it.
