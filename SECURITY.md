# Security policy

Report a vulnerability in a Metis gateway by email to `contact@astraqcyberdefence.com`, with the subject `SECURITY: <short description>`. Do not open a public issue: publishing it before a fix puts everyone who runs a gateway at risk.

Include:

- what the vulnerability is and what it lets someone do
- the steps to reproduce it, with a proof of concept if you have one
- the gateway (Resend, SES or Cloudflare), its version or commit, and its database and file store
- whether you plan to publish it, and when

The [Metis Suite security policy](https://github.com/trymetis/metis/blob/main/SECURITY.md) covers these gateways too: response times, coordinated disclosure, what is out of scope and safe harbour.

Security fixes go into `main` and the latest release of each gateway.

`crates/e2e/tls/receiver/cert.key` is a private key committed for the end-to-end tests. It belongs to `hooks.kilnworks.test`, a name no real site has, so it is not a vulnerability.
