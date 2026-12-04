-- How this Firetower hands a message to a mail server.
--
-- One row, like `installation` and `update_checks`. A relay belongs to the
-- deployment rather than to an organisation inside it: there is one container
-- per customer, it sends as one address, and an org id on every row would be a
-- column that is always the same value.
--
-- **The secret is not here.** It goes to the vault at `mail/smtp` with no
-- owner — the installation's own, like `connector-client` — and this row
-- carries `has_secret` and nothing else, so no query against this table can
-- return a password and no code path exists that reads one back. Following
-- `crates/ft-server/src/api/connectors.rs`, which already ships that shape for
-- an OAuth client somebody pasted in by hand.
--
-- **Every column is nullable and the row may be empty.** No mail configured is
-- the expected state for a self-hoster, not a half-written one: the row exists
-- from the first write and `host IS NULL` is how the product says "this
-- Firetower cannot send email", which is a sentence it has to be able to say
-- cleanly rather than an error to report.
--
-- **And it is not the only source.** `FIRETOWER_SMTP_URL`,
-- `FIRETOWER_MAIL_FROM` and `FIRETOWER_PUBLIC_URL` outrank whatever is here,
-- per field, so a hosted deployment is configured by the environment it was
-- started with and a write to a field one of them has taken is refused and
-- names the variable, rather than being taken and quietly discarded. See
-- `crates/ft-server/src/mail.rs`.
create table mail_settings (
    singleton   boolean primary key default true check (singleton),
    host        text,
    -- Separate from the host rather than inside it. 587 and 465 are the two
    -- numbers anybody types and they mean different encryption, so they are
    -- two fields on the wire and two controls on any screen that draws them;
    -- a stored `host:port` would have to be split to fill either one in.
    port        integer check (port is null or (port > 0 and port < 65536)),
    -- How the connection is encrypted. `starttls` upgrades a plain connection
    -- and `tls` is encrypted from the first byte; `none` sends the credential
    -- in the clear and is only reasonable on a host the operator controls.
    security    text not null default 'starttls'
        check (security in ('starttls', 'tls', 'none')),
    -- Absent for a relay that wants no credential, which is the ordinary shape
    -- of an SMTP server on the same private network.
    username    text,
    -- Whether the vault holds a password for the username above. The whole of
    -- what this table may ever say about it.
    has_secret  boolean not null default false,
    -- What recipients see in the From line, and reply to. A display name and an
    -- address, or a bare address.
    mail_from   text,
    -- The address every link in every message is built from.
    --
    -- Never a request's `Host` header. A link built from a header the caller
    -- chose is a link delivered to a server the caller chose, which is how an
    -- emailed credential reaches somebody else — so this is configuration or
    -- it does not exist, and `mail::Origin` has no constructor that can see a
    -- request.
    public_url  text,
    -- Who wrote it last, for the same reason every other operator-facing row
    -- carries one: the next person asking "who turned this on" has somewhere
    -- to read.
    updated_by  text,
    updated_at  timestamptz not null default now()
);
