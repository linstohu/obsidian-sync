# Security policy

Obsync is a security boundary in front of CouchDB: it decides which device may
read and write which notes. We take reports seriously and are grateful for them.

## Reporting a vulnerability

**Please do not report security problems in public issues, discussions or pull
requests.**

Report them privately through GitHub:
[**Report a vulnerability**](https://github.com/linstohu/obsync/security/advisories/new)
(the *Security* tab → *Report a vulnerability*). Only the maintainers can see
the report.

A useful report includes:

- the Obsync version (`./obsync version`) and how it is deployed;
- what an attacker can do, and what they need first (network position,
  a device token, an administrator account, access to the host…);
- steps or a proof of concept that reproduce it;
- the relevant configuration and log lines, **with tokens and passwords
  removed**.

## What happens next

- We acknowledge your report within **7 days**.
- We confirm whether it is a vulnerability, and how severe, within **14 days**,
  and keep you updated until it is resolved.
- We fix it in a new release, then publish a GitHub security advisory that
  describes the problem and the fixed version. With your agreement we credit you
  in the advisory.
- Please keep the details private until the advisory is published. If a fix
  takes longer than 90 days, we will agree a disclosure date with you.

## Supported versions

| Version | Security fixes |
|---|---|
| Latest 1.x release | ✅ |
| Older 1.x releases | ❌ upgrade to the latest 1.x |
| Before 1.0 | ❌ |

Within 1.x, configuration files, the control store and the admin API stay
compatible, so upgrading to the latest release is always the fix. See the
[upgrade steps](docs/08-deployment-operations.md).

## Scope

**In scope**

- The `obsync` binary: the sync plane, the admin plane and its API, the
  reconciler, and the CLI.
- The web console.
- The reference deployment (`deploy/`) and the release artifacts: images,
  `compose.yaml` and scripts.

Examples of what we want to hear about: a device reaching another vault or a
request outside the sync allowlist; a device credential working on the admin
plane or the reverse; bypassing authentication, lockouts or the admin entry
restrictions; a secret appearing in a log, an API response or the audit log;
CouchDB becoming reachable from outside through Obsync.

**Out of scope**

- Vulnerabilities in CouchDB or the Self-hosted LiveSync plugin themselves;
  please report them to [Apache CouchDB](https://couchdb.apache.org/) and
  [Self-hosted LiveSync](https://github.com/vrtmrz/obsidian-livesync).
- Deployments that go against the documentation, such as publishing CouchDB's
  port or serving the sync plane over plain HTTP on an untrusted network
  (Obsync warns about both).
- Attacks that need root on the host or access to the data volumes.
- Denial of service by sheer traffic volume.
- Missing hardening without a demonstrated impact.

When in doubt, report it anyway.

## Security model

The design is documented in [docs/03-security.md](docs/03-security.md),
including the threat model and the
[remaining risks](docs/03-security.md#9-剩余风险与部署建议) deployers should know
about. In short:

- CouchDB publishes no ports; everything reaches it through Obsync, with a
  storage account limited to one vault.
- Each device has its own login and server-generated token, stored only as a
  SHA-256 digest and compared in constant time.
- The sync plane and the admin plane are separate listeners with separate
  credentials, and the sync plane denies every request not on its allowlist.
- Administrators sign in with a password hashed with Argon2id. Whether the
  console is reachable from outside is the deployer's choice.
- Repeated failures lock out the address or device; failures, changes and
  warnings are written to the audit log. Secrets never are.

## Verifying release images

Release images are built by GitHub Actions from a version tag, signed with
cosign (keyless), and published with an SBOM and build provenance. To verify
an image before running it:

```sh
cosign verify ghcr.io/linstohu/obsync:X.Y.Z \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com \
  --certificate-identity-regexp '^https://github\.com/linstohu/obsync/\.github/workflows/release\.yml@refs/tags/v'
```
