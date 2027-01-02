# SES gateway

The gateway in `crates/gateway-ses`, one AWS Lambda function: its builds, how it tells its events apart, how it sends through SES, and how mail arrives. Paths are relative to the repository root.
How a gateway is assembled is in [architecture.md](architecture.md), its storage in [db.md](db.md), and setting one up in [cli.md](cli.md).

## Code map

| Concern | Where |
| --- | --- |
| Startup and assembly | `crates/gateway-ses/src/main.rs` → `run` |
| Settings | `crates/gateway-ses/src/{settings,database,blobs}.rs` |
| Telling events apart | `crates/gateway-ses/src/events.rs` → `Events::handle` |
| Sending | `crates/gateway-ses/src/send.rs` → `SesSender` |
| Deferred work | `crates/gateway-ses/src/platform.rs` → `LambdaPlatform::settle` |

## How it works

- **One function takes every event and tells them apart by shape**: a message from SES, a sending event from SNS, the daily schedule, or else an HTTP request.
- **Receiving.** An SES receipt rule writes the message to S3 and then invokes the function, which reads it under `SES_INBOUND_PREFIX` and its SES id, stores it, and deletes the object.
- **Sending.** SES takes the raw message `api` built. Bcc is cut from its headers, and every recipient goes in the destination.
- **Delivery events** reach the function through the SNS topic of the configuration set in `SES_CONFIGURATION_SET`. Each send carries an `account` tag, because an event names only SES's id.

## Rules

- **A build links one database driver and one blob store, chosen by feature**, Postgres and S3 by default.
  - The SQLite, Turso and `blob-local` defaults sit under `/mnt/data`, because Lambda mounts EFS only under `/mnt/`.
- **What Lambda supplies is not a setting**: the region and the role's keys come from its `AWS_*` variables.
- **A relayed part holds at most 4.5 MB**, because Lambda takes 6 MB a request and a file's bytes reach it a third larger. S3 takes no part under 5 MiB, so with a bucket relay is refused and files go by link.
- **Responses stream, so a large message or file passes Lambda's 6 MB limit**, and the function URL's invoke mode is `RESPONSE_STREAM`.
  - Function URLs stream only outside a VPC, so a function inside one, for RDS or EFS, gives streaming up.
- **Deferred work is finished before the function returns**, because Lambda freezes it once it answers.
- **Migrations run during init, before the first event.** Functions starting together are safe ([db.md](db.md)).
- **A request is finished though its caller has gone**, because Lambda does not stop a function when the caller's connection breaks.
- **SES replaces the Message-ID, and the Sent copy is stored under the new one**, so replies thread. Its host differs in us-east-1.
- **`FromEmailAddress` is the bare address**, so an IAM policy on `ses:FromAddress` matches it.
- **`SES_INBOUND_BUCKET` defaults to `S3_BUCKET`, and is required under `blob-local`**, because SES writes mail only to S3. The receipt rule's prefix equals `SES_INBOUND_PREFIX`.
- **A message whose spam, virus or DMARC verdict is `FAIL` goes to Spam.**
- **Emptying old trash and deleting old uploads needs an AWS schedule that invokes the function daily.** Without one `MAIL_EMPTY_TRASH_DAYS` and `DRIVE_EMPTY_TRASH_DAYS` do nothing, and attachments uploaded but never used stay. What a cut-short run leaves, the next one takes.
- **Log lines carry no colour or time**, because CloudWatch stamps each one, and are JSON when Lambda's log format is.
- **HTTP is read through `LambdaRequest`, which `lambda_http` hides from its docs**, so an upgrade can move it.

## Deliberate limits

- **A failure to handle an event returns an error**, so Lambda's own retries apply to mail and delivery events.
