# The mail path

Confirmed by reconnaissance: **Firetower cannot send email at all.** No
`lettre`, no SMTP, no SendGrid, no Resend, no Postmark — nothing in
`Cargo.lock` and nothing in either client. This is not a feature being
extended; it is a subsystem that does not exist.

That matters more than it sounds. Three of the four things in v1 — verified
email, magic links, emailed codes — are downstream of it, and so is every
recovery flow. It is the first ticket, and nothing else can be demonstrated
until it lands.

## One transport, not two

The temptation is a provider abstraction: an SMTP implementation for
self-hosters and an HTTP API implementation for the cloud, behind a trait.

**Do not.** Every provider worth using in cloud — Resend, Postmark, SES,
SendGrid — speaks SMTP. One implementation, configured by environment,
serves both deployment shapes: a self-hoster points it at their own server,
and we point it at a provider's relay. Half the code, one path to test, and
the operator keeps the choice of provider rather than inheriting ours.

```
FIRETOWER_SMTP_URL=smtps://user:pass@smtp.example.com:465
FIRETOWER_MAIL_FROM="Firetower <no-reply@example.com>"
FIRETOWER_PUBLIC_URL=https://acme.firetower.cloud
```

`FIRETOWER_PUBLIC_URL` is not optional once mail exists. Every link in every
email is built from it, and a link built from a request's `Host` header is a
link an attacker chooses — which is how a magic link gets delivered to
somebody else's server.

### What one transport costs

SMTP gives no delivery receipts, no bounce webhooks and no per-message
identifiers. In cloud that means complaints and hard bounces are invisible to
the product, which is a deliverability problem at scale rather than a
correctness one. Accepted for v1, written down here so it is a known cost
rather than a surprise; the trait can arrive the day bounce handling earns
its keep.

## No mail path is a first-class state

Most self-hosters will never configure SMTP. That is the expected case, not
an error, and the product must behave well in it:

- The methods that need mail are **absent from `auth_modes`**, so the door
  never draws a control that cannot work.
- The `Sign-in` pane says mail is not configured and links to where it is set,
  rather than offering a toggle that silently fails.
- Password sign-in continues to work, unchanged, forever.
- An administrator adding a person falls back to today's temporary-password
  handoff instead of an emailed invitation.

A deployment whose only configured method depends on mail, with no mail, is a
locked door. `firetower passwd` on the CLI is the floor, and start-up should
refuse rather than boot into that state.

## Related: the lockout is in memory

Reconnaissance found the login lockout (`api/auth.rs`, `ATTEMPTS = 10`,
15-minute `LOCKOUT`) held **in memory**. Behind a VPN that is fine. On the
internet it is two defects at once:

1. **It does not survive a restart.** Any attacker who can cause or wait for
   a container restart gets a fresh ten attempts, and in cloud we restart
   instances for deploys.
2. **It is keyed per username.** That is a user-enumeration oracle, and it
   lets anyone lock out any user they can name, indefinitely, for free.

Both have to be fixed before public exposure, and the fix belongs with this
work rather than with the audit remediation: the same throttle has to cover
codes and magic links, which do not exist yet. Durable storage, keyed on both
the account and the source address, with the account dimension failing
*closed* for the attacker and *open* for the real owner — a legitimate sign-in
from a known device must not be blocked by somebody else's brute force.
