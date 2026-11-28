# Which surface a feature belongs on

There are three: the **app**, the **mobile app**, and the **CLI**. The app is
one bundle (`desktop/`) in two shells — the desktop window, and a browser tab
the control plane serves it to at `/`. There used to be a fourth, the
administration site in `web/`; everything it did moved into the app and the
site was deleted.

This is the rule for deciding where something new goes *inside the app*,
written down because it was re-derived three times and came out differently
each time.

## The rule

> **Bound to you → your side of the app. Bound to the organisation → its
> Organisation panes.**

Your side is this Firetower *seen from where one person sits*: their machines,
their credentials, their workspaces, the things they can reach. The
Organisation panes are the installation *as an institution*: who exists, what
they may be, how they authenticate. Before the site was deleted, this line was
the line between the desktop and the web.

Two corollaries, both of which have been got wrong:

* **Inline creation is fine for things shaped like the work, never for things
  shaped like the organisation.** The sharing sheet makes a directory without
  leaving, because a directory exists to hold the thing being filed and is
  meaningless without it. It does not make a team or a person, because both
  outlive every resource they were ever granted on. Saving a file may create a
  folder; it may not create an employee.

* **The subject decides, not the audience.** A repository is organisation-scoped
  as a record — one row, one setup script, one mirror — but what opens it is the
  token of whoever is asking, so it is a thing you work *with* and it lives on
  your side. That an administrator can *see* every machine does not make
  machines administrative.

## Where things landed

| | Yours | Organisation |
|---|---|---|
| Workspaces, sessions, tasks | **own** | — |
| Machines, agents, repositories, integrations, vault | **own** | — |
| Sharing one resource; exceptions on it | **own** | — |
| Directories, and grants on them | **own** | — |
| Teams — granting one access | **own** | — |
| Teams — who is in one | read | **own** |
| People — who exists | read | **own** |
| Invite, roles, disable, delete | — | **own** |
| SSO, password policy, trusted proxy, deployment settings | — | **own** |
| First boot, sign in, replacing a password somebody else set | — | — (the door, before either: `Connect`, `Setup`, `ReplacePassword`) |
| A forgotten password | — | — (the CLI: `firetower passwd`) |

Mobile reads and starts work. It writes no access of any kind.

## Two things this rule is not

**It is not a security boundary.** A desktop that does not draw *make
administrator* does not stop anybody calling `PATCH /api/v1/users/{id}`. Every
one of these endpoints enforces its own rule server-side and must carry on doing
so, whatever the screens look like.

**It is not a reason to write anything twice.** There is one web client, and
both halves of the rule live in it. Where a thing genuinely belongs on both
sides, the answer is one component imported twice, not two implementations
kept in step by discipline — which is what the deleted site and the app were,
and `filing.ts` had drifted between them.

## No link out

The app used to link administrators to the administration site at its base
address. There is nowhere to link to now: the control plane serves the app
itself, and the three addresses the site answered — `/login`, `/setup` and
`/account` — redirect into it, so an old bookmark lands on the app rather than
on a 404.
