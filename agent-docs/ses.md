# SES gateway

The Lambda gateway in `crates/gateway-ses`: its build features, its settings, how it receives HTTP requests and SES and SNS events in one function, how it sends through SES and how mail arrives. Paths are relative to the repository root.
The crates it assembles are in [architecture.md](architecture.md), the stores it runs on in [db.md](db.md), and the contract it serves in [contract.md](contract.md).

## Code map

| Concern              | Where                                                                       |
| -------------------- | --------------------------------------------------------------------------- |
| Startup and assembly | `crates/gateway-ses/src/main.rs` → `run`                                            |
| Settings             | `crates/gateway-ses/src/settings.rs` → `SesSettings`; `database.rs` and `blobs.rs` → their settings structs |
| Event dispatch       | `crates/gateway-ses/src/events.rs` → `Events::handle`                               |
| Sending              | `crates/gateway-ses/src/send.rs` → `SesSender`                                      |
| Deferred work        | `crates/gateway-ses/src/platform.rs` → `LambdaPlatform::settle`                     |

## Rules

- **A build links exactly one database driver and one blob store, chosen by feature: `db-sqlite`, `db-libsql`, `db-turso` or `db-postgres`, and `blob-s3` or `blob-local`.** The default is `db-postgres` with `blob-s3`; `exactly_one!` stops a build with none or two of either.
  - Postgres, RDS included, is reached through a plain connection string in `DATABASE_URL`.
  - The SQLite and Turso files default to `/mnt/data/gateway.db` and the `blob-local` directory to `/mnt/data/blobs`, because Lambda mounts EFS only under `/mnt/`.
  - `blob-s3` gives the browser links, so its bucket needs the CORS rule in [contract.md](contract.md).
- **One function takes every event and tells them apart by shape**: a record with `eventSource` `aws:ses` is a received message, one with `EventSource` `aws:sns` is a sending event, and anything else is an HTTP request from a Function URL, API Gateway or a load balancer.
  - HTTP is read through `lambda_http`'s `LambdaRequest`, which the crate marks hidden, so a `lambda_http` upgrade can move it.
- **HTTP responses stream**, so a raw message, an attachment or a relayed drive file passes Lambda's 6 MB buffered limit; the function URL's invoke mode is `RESPONSE_STREAM`.
  - Function URLs stream only outside a VPC, while RDS and EFS put the function inside one; a deployment on either gives up streaming.
- **Nothing is configured that Lambda already supplies**: the region and the role's keys come from `AWS_REGION`, `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` and `AWS_SESSION_TOKEN`, and `S3_ENDPOINT` defaults to the region's S3 address.
- **Log lines carry no colour or time, because CloudWatch stamps each one, and are JSON when Lambda's `AWS_LAMBDA_LOG_FORMAT` is `JSON`.**
- **Migrations run once per execution environment, during init, before the first event.** Environments starting together are safe, because the runner re-reads its record when a batch fails.
- **SES takes the raw message `api` built, so nothing is rebuilt.** The Bcc header lines are cut from the bytes and every To, Cc and Bcc address goes in the destination.
  - `FromEmailAddress` is the bare From address, so an IAM policy limiting `ses:FromAddress` matches it.
  - SES replaces the message's Message-ID with `<MessageId@REGION.amazonses.com>`, or `@email.amazonses.com` in us-east-1, and the Sent copy is stored under that one, so replies thread.
  - Each message carries an `account` tag, because a sending event names only SES's message id.
  - `SES_CONFIGURATION_SET` names the configuration set whose event destination is the SNS topic that invokes the function.
- **A receipt rule writes each message to S3 and then invokes the function**, which reads it from `SES_INBOUND_BUCKET` under `SES_INBOUND_PREFIX`, empty by default, and the SES message id.
  - `SES_INBOUND_BUCKET` defaults to `S3_BUCKET` under `blob-s3`, and is required under `blob-local`, because SES writes received mail only to S3.
  - The rule's S3 action prefix must equal `SES_INBOUND_PREFIX`.
  - The inbound client uses path-style requests in the function's region, or `SES_INBOUND_REGION` when the bucket sits in another receiving region.
  - The SES message id is the provider id: the object is read only when `api`'s `unstored` finds a recipient account that does not yet hold it, and deleted once stored, or at once when no recipient is claimed or all hold it.
  - A message whose spam, virus or DMARC verdict is `FAIL` goes to Spam.
- **Sending events `Send`, `Delivery`, `DeliveryDelay`, `Bounce`, `Reject` and `Rendering Failure` update the Sent message's delivery**; `Complaint` and the rest are ignored, as is an event without the tag; an event for a message not stored yet waits for it.
- **An AWS schedule that invokes the function once a day empties old trash** (`api`'s `sweep`), from EventBridge Scheduler or an EventBridge rule: both send a `Scheduled Event`. The deployment creates the schedule; without one `GATEWAY_EMPTY_TRASH_DAYS` does nothing.
  - A run Lambda cuts short leaves the rest to the next one, and an account that fails makes the invocation fail, so Lambda retries it.
- **Work deferred during an event runs before the function returns**, because Lambda freezes the environment once it answers.

## How it works

- **Startup.** Read the settings, load the AWS configuration, open the database and S3, migrate, build the `Gateway` from `stores`, and hand `Events::handle` to the Lambda runtime.
- **An event.** Dispatch by shape, handle it, then await every deferred task, including tasks those tasks defer.

## Deliberate limits

- **A handling failure returns an error**, so Lambda's retries for asynchronous invocations apply to SES and SNS events.
