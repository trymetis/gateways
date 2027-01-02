# Gateway contract

What every gateway promises over `/v2`: resources and accounts, sign-in, the rules of mail, drive, contacts and calendar, search, notifications, and how the spec is released. Paths are relative to the repository root.
Every route, with its fields and its credential, is in `spec/openapi.json`; this file holds the behaviour a schema cannot say. The crates behind it are in [architecture.md](architecture.md).

## Code map

| Concern | Where |
| --- | --- |
| Traits, types, `parse_mail`, `parse_search` | `crates/contract` |
| Routes, OAuth, pages, notifications | `crates/api` → `build_router` |
| Invitations | `crates/api/src/calendar/invite.rs` sends, `arrival.rs` reads, `import.rs` takes a file |
| The spec | `crates/api/src/openapi.rs` → `ApiDoc`; written by `crates/api/src/bin/openapi.rs` |
| Releasing the spec | `.github/workflows/spec.yml`, `.github/scripts/spec-check.sh` |

## How it works

- **Connecting an app.**
  1. The admin creates a client, by hand or with `metis-gateway client create` ([cli.md](cli.md)), and sets its domain, redirect address and push flag.
  2. The app takes a client token and reads `/v2/capabilities` to learn what the gateway serves.
  3. A person signs in and consents on the gateway's page, or gives the app an account token, and the app gets tokens for that account.
  4. The app calls the resources with the account's token, and subscribes to changes with its client token.
- **Setting a password.** The admin gives a new account a first password, or a link where the person sets one. Each password comes with recovery codes, and one of them, or a new link, sets the next password.
- **Following changes.** A subscription posts each change to the app. After a failure the next notification carries `missedSince`, and the app reads that resource's `changes?since=` to catch up.

## Rules

### Resources and accounts

- **A gateway serves any of four resources: mail, drive, calendar and contacts**, to every account or to none. An account has one of each, so no route names a resource's owner.
- **Every route of a served resource is there, search included.** There are no feature flags and no `501`; what only some providers know, such as delivery status, is an optional field.
- **An account is `name@domain`, whether or not the gateway serves mail.** The admin creates it, may set its first password, and never changes it afterwards.
- **Deleting an account is soft**: it cannot sign in, its grants and subscriptions end, and mail for it is dropped, but its data stays and its name stays taken until `purge`. `restore` brings back everything but the dropped mail.
- **`/v2/capabilities` answers what each of the four resources offers, and `null` for one that is not served.** Mail and the drive name the days after which their trash is deleted, `null` when it is kept.
  - Mail also names the largest message its provider takes, so an app can warn before sending. Attachments count as sent, a third larger than their files.
- **Everything but emptying old trash happens when something is used**, so an expired token or link is refused at its next use and its row stays stored.

### Wire format

- **Fields are camelCase; the OAuth endpoints use RFC 6749's snake_case**, because OAuth clients expect those names.
- **An optional field is written as `null`, never left out.** In a `PATCH`, an absent field stays, `null` clears it and a value sets it.
- **Times are RFC 3339 in UTC and dates are `YYYY-MM-DD`.** An event's time is `{ "date" }`, or `{ "dateTime", "timeZone" }` where `dateTime` has an offset or is local to the zone, which keeps a repeating event at its hour across daylight saving.
- **A list answers `{ items, next }`** with a cursor, and no total, because counting costs a query the list does not need.
- **Addresses compare in any letter case, the part before the `@` included**, and are answered as they were written.
- **Text that ends up in a mail header refuses control characters**, so a line break cannot add a header.
- **An error answers `{ "error", "code" }`: a sentence for a person, and a word an app can act on.** The sentence may be reworded and the code never changes.
  - A status with several causes an app handles differently has a code for each, as `409` for a taken name and for a folder in the trash. Any other status has one code.
  - The spec lists the codes as examples and not as a closed list, because a new one must not break an app. An app takes one it does not know by its status.
- **The statuses that need a word:**

| Status | Meaning |
| --- | --- |
| `403` | the wrong kind of credential for the route, or no grant for the resource |
| `412` | an `If-Match` that does not match |
| `422` | the mail provider refused the message and would again, so the sentence is its reason |
| `429` | sign-in or `/account/password` is held back after failed attempts |
| `503` | the storage or the mail provider cannot be reached |

### Search

- **A search is `{ query, timeZone, cursor, limit }`, where `query` is one string**: `tag:value` or `tag:"value"`, joined with uppercase `AND`, `OR` and `NOT` and grouped with parentheses.
  - Terms side by side join with `AND`, which binds tighter than `OR`.
  - A word with no tag matches when any of the resource's default tags does.
- **`after:D` and `before:D` exclude the day D itself**, in the zone given; a missing or unknown zone answers `400`.
- **Each resource has its own tags**, and an unknown one answers `400`. A store runs the whole query, so nothing is filtered afterwards.
- **A calendar search also takes `from` and `to`**, because a repeating event has no single time to match, and answers occurrences as the list does.

### Clients and tokens

- **The gateway is an OAuth authorization server at the root of its address**, because its pages post to fixed paths. The address is `https`, or `http` where only this machine or a private network can reach it.
  - Private means loopback, the private address ranges with the shared one Tailscale uses, a name without a dot, and a name under `.localhost`, `.local`, `.internal` or `.home.arpa`. The name alone decides, and is never looked up.
  - Over `http` beyond `localhost` a browser drops the sign-in cookie, so a person gives their password each time.
- **A gateway offers at least one sign-in: its pages or account tokens.** Its OAuth metadata says which: `grant_types_supported` lists them, and a gateway without the pages leaves `authorization_endpoint` out and serves no `/oauth/authorize` or `/account/password`.
- **A client is a name, a domain, one redirect address on that domain and a push flag.** Nobody can sign in for it until the redirect address is set, and an unknown client or address is refused before any page.
- **`/oauth/authorize` requires `state`**, so a code from one sign-in cannot be planted in another.
- **A grant is one account for one client.** Authorizing again adds the new scopes to it, and skips consent when it holds them already. `prompt=select_account` lets a person choose another account.
  - `login_hint` names the account an app expects, by address or name. When another one is signed in, the page asks for the hinted one's password. A person can still sign in as someone else, so the app checks which account came back.
- **An account token stands in for a person's password at a browser**, so a gateway no browser reaches can connect an app. The admin creates it, and it opens the whole account until it is revoked.
  - A client exchanges it at `/oauth/token` by RFC 8693, as an `access_token` in `subject_token`, for the tokens a sign-in gives. It opens no route itself, and no client can use it without a secret of its own.
  - Revoking it ends each grant it was the last account token to sign in to, a later browser sign-in to that grant included. Signing an account out of its apps revokes all its tokens, or an app would sign in again.
- **Access tokens are short-lived and refresh tokens never expire but are replaced on every use.**
  - For a short while the replaced one answers the same new pair, so two workers refreshing at once both succeed. After that, using it ends the grant.
  - The new pair is derived from the old token with the gateway's token key, so it can be answered twice while only hashes are stored.
- **`/oauth/revoke` with either token ends the whole grant and its subscriptions**, so a client that disconnects makes one call.
- **A client token manages subscriptions and reads capabilities, and never reads an account's data**, so a client secret alone opens no account.
- **Tokens and secrets are random strings stored as sha256 hashes, each with a prefix naming its kind**, such as `mga_` or `mgk_`, so a leaked one is recognisable and one of the wrong kind is refused before any lookup.
- **The admin key is a static secret, and the environment holds only its hash.** It manages clients and accounts, and every other route refuses it.
- **`/v2/health` tells nothing about the gateway.** `/v2/admin/status` tells its version, to the admin alone, so nobody else learns which release to attack.

### Passwords and pages

- **`/account/password` is the only page that sets a password**, with the account's name and either a link from the admin or a recovery code. Each works once.
  - A recovery code reads in either case, with `O` as `0` and `I` and `L` as `1`, so one copied by eye still works.
- **Setting a password replaces the recovery codes and ends every other link and every sign-in.** Connected apps stay connected unless the person ticks the box that signs them out.
  - When signing them out fails, the page still shows the new codes, because they are shown only once.
- **The sign-in cookie and the consent page are signed over the account's credential stamp**, which changes with the password, so a page opened before it connects no app after it.
- **The pages load nothing from another site**: their fonts are served by the gateway, under the SIL Open Font Licence.

### Profile and avatar

- **`/v2/account` answers the avatar as a data URL**, because an app shows it where no token is sent: the uploaded picture, or an SVG drawn from the account's name.
- **An uploaded avatar is a small square WebP kept in the database.** The gateway reads only its header and never encodes an image, so the client makes it.

### Mail: sending and receiving

- **A message is sent from the account's own address and needs a recipient.** A draft carries its reply headers as text, and becomes the Sent copy under the same id.
- **An attachment is the file itself, one in a stored message, or an upload.** An upload takes a file no single request could hold, and lets a draft be saved often without sending its files again.
  - It is started, sent and completed as a drive's upload is, by link or `relay`, and its bucket needs the same CORS rule.
  - Any number of drafts and sends may name it, and each keeps its own copy. One unused for a day is deleted, so an undone send still finds its files.
  - One that could not fit in a message the provider takes answers `413` when it starts, before its bytes are sent.
- **A message that was sent but could not be stored answers `200` with `{ "id": null }`**, because an error would make the client send it again.
- **Mail arrives only for accounts that exist.** Mail to `name+anything` arrives for `name`, which an account's name cannot imitate because it holds no `+`.
- **The same message arriving twice is stored once**, matched by its Message-ID and by the provider's id. The Sent copy does not count, so mail to oneself is in both folders.
  - `deliveredTo` lists the account's addresses it came to, which the headers leave out for a Bcc or a mailing list.
- **An unreadable header never drops a message**; what does not read is left out, and an unreadable date is the arrival time.
- **A provider's spam or virus verdict files the message in Spam.**
- **A delivery event older than the stored one is ignored**, and one that arrives before the Sent copy waits for it, because providers report out of order.

### Mail: folders and conversations

- **`DELETE` moves a message to Trash, and deletes it for good when it is there already.** `restore` moves it back to the folder it left, and any message not in Trash to the inbox.
- **A call for many messages changes the ones that exist and answers the ids that do not**, as `missing`.
- **A thread is keyed by the first Message-ID in `References`, else `In-Reply-To`, else its own.**
- **A conversation leaves Trash and Spam out of its count and preview**, and opening it answers every message with its folder.
  - A message deleted for good leaves `{ date, deletedAt }` and nothing else about it, until the conversation has no message left. A draft leaves nothing.
- **`MAIL_EMPTY_TRASH_DAYS` deletes permanently, once a day, what has been in Trash or Spam that long**, counted from when it was put there. Without it nothing is deleted by itself.

### Drive

- **A folder holds a name once.** Creating, renaming, moving or copying onto a taken name answers `409`, while an upload and a restore take the next free name, because refusing would come after all the bytes were sent.
- **Moving to the trash and deleting for good are two requests**, so repeating one never deletes what was only to be put away.
  - An entry in the trash still counts as used and downloads, but cannot be changed. Its `trashedFrom` is the folder it was in, `null` at the root, and that folder may be deleted by then.
  - A restored entry goes back to its folder wherever that is by then, or to the same path, made again, when the folder is gone.
  - The change log says `deleted` when an entry is trashed and `created` when it is restored, and nothing when it is deleted from the trash.
- **`DRIVE_EMPTY_TRASH_DAYS` does for the drive what the mail setting does for Trash**, and cancels uploads left unfinished as long.
- **A copy is a new entry on the same stored file**, so no bytes move, and it counts once in the quota.
- **A download or upload is a link the browser uses, or `relay`**, where the app's server moves the bytes with the account's token. The file store decides which.
  - An upload by link is always in parts, a small file in one, because the store ends the links with the upload. A link for a whole file would work until it expires and could replace a completed file.
  - A relayed part is never larger than the gateway can receive, whatever `STORAGE_PART_BYTES` says.
- **A download link saves the file under its name and type**, because the store knows neither. Opening it always downloads; an app that shows a file loads the link into its own page.
- **An upload ends when it is completed or cancelled, or when its folder is trashed or deleted**, and nothing can be sent to it afterwards.
  - Completing it takes no list of parts: the gateway asks the file store which ones came by link, and records the relayed ones itself. A missing part or a wrong size answers `409` and leaves the upload open.
- **An upload past `DRIVE_MAX_BYTES` answers `413` when it starts and again when it completes**, because others may have finished in between; it can complete later, once there is room.
- **A bucket reached by link needs a CORS rule for the app's address**: `GET` and `PUT`, and the header `content-type`. `metis-gateway add --app` sets it, and no gateway checks it.

### Contacts

- **A contact is changed with `If-Match` and its `etag`**, so two edits never overwrite each other. `*` matches any version.
- **A group has a name no other group has, and a contact lists the groups it is in.** Deleting a group keeps its contacts, which count as updated; renaming one changes no contact.
- **A birthday is `YYYY-MM-DD`, or `--MM-DD` when its year is not known.**
- **The export is one vCard 3.0 file.** A label that is not one plain word, and a birthday without a year, are written the way Apple's contacts write them.

### Calendar: events

- **A repeating event is listed occurrence by occurrence, each with its own id.** That id changes, answers or deletes the one occurrence, and the series' id all of them.
  - An occurrence changed on its own keeps the answers given to its series and is found by its own title and time only.
- **Every event has one group, and `primary` is the group of one that names none.** `primary` can be renamed but not deleted, and deleting another group moves its events there.
  - A group's slug is made from its first name and never changes, so two names that make one slug are one group. An occurrence is always in its series' group.
- **The calendar and each group can have one private link**, an `.ics` address other apps read without a token.
  - It carries no version, because other apps keep it for years, and works without a password or an app, so neither ends it; a reset or a deletion does, its group's and its account's included.
  - Its secret is stored as it is, so it can be shown again: a stolen database holds the events already.
- **Meeting details are stored as a client gives them.** A gateway never creates a meeting room.

### Calendar: invitations

- **On a gateway with mail, changing an event with guests emails them, and no request asks for it**: an invitation when added, an update when what they see changes, a cancellation when dropped.
  - The email goes out before the change is stored, so a refused email leaves the calendar as it was.
  - A new time or repeat rule sets every answer back; any other change keeps them. One email takes at most 50 guests.
- **Answering or deleting an event one was invited to emails its organizer.** Any other change to it is the account's own copy, and the organizer's next update replaces it.
- **An invitation that arrives outside Spam is added to `primary`, unanswered.** An update or cancellation counts only from the organizer's address and when newer, and an answer only from the guest it speaks for.
  - No email changes an event the account organizes, other than a guest's answer.
- **Importing a calendar file adds its event and emails nobody.** A file that cannot be read whole answers `400`, unlike an email, because its sender waits for an answer.
  - One with guests and no organizer is refused, because the account's next change would email people it never invited.
  - A newer file naming another organizer is refused, so a stranger's file cannot take a meeting over.

### Subscriptions and notifications

- **A subscription covers one scope of one account's resource**: a mail folder, a drive folder, a calendar group, or all contacts. It expires unless renewed.
- **It needs the client's push flag, a live grant for that resource, and an address on the client's domain, under the gateway address's rule for `http`**, and ends with the grant, the client or the account.
- **A notification holds the changes one request made, up to 100**, because Lambda and the Worker cannot hold a batch across requests.
  - Each change says where the item is and where it was, so a move is told apart from an edit.
- **It is signed with the gateway's Ed25519 key over `<timestamp>.<body>`**, published at `/.well-known/jwks.json`; a receiver refuses a timestamp more than 300 seconds off.
  - The private key comes from the environment, so a leaked database forges nothing, and a new key is published beside the last one.
- **It follows no redirect and times out after 5 seconds.** A failure is remembered from its first change until a delivered notification has carried `missedSince`; a `410` ends the subscription.
- **Every change is kept**, so any `since` lists everything after it. An edit made behind the gateway's back reaches no feed.

### The spec

- **The path is the version**: any gateway and any app that speak `/v2` work together. A breaking change belongs in a new path version, which is the spec's major number.
- **`ApiDoc` lists every route and schema, and a test fails when `spec/openapi.json` differs.** Another checks that every route is both in the spec and served, because the router is a separate list.
  - A checked string is a plain `string` in the spec, through the aliases in `crates/utoipa-config`; one missing there does not compile. `utoipa` ignores them in a path parameter, which is written as `String`.
  - A field the gateway always answers is marked `schema(required)` even when it can be `null`, because a generated client otherwise takes it for missing.
  - An operation id is unique across resources, because generators refuse a spec that repeats one.
- **Pushing `spec-v<version>` releases the spec and the test gateway** once the version matches and `oasdiff` finds no breaking change since the last release. A new major and an `-rc.N` are compared with nothing.
- **An app takes the spec from the release's `gateway-spec.tgz` by its address**, so its lockfile holds the file's hash and a replaced file fails the install.

## Deliberate limits

- **A gateway that cannot serve every route of a resource cannot offer it.**
- **A second calendar or address book is a second account.**
- **An invitation's sender is known by the From address alone**, so a forged one is stopped by the provider's spam verdict or not at all.
- **An invitation stays plain mail when its time zone is unknown or it changes "this and all following" occurrences**, because neither can be placed truthfully.
- **When an arriving invitation cannot be added, it is logged and its email is kept**, because losing mail is worse than losing the event.
