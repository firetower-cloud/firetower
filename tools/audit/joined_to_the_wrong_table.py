#!/usr/bin/env python3
"""**Is a column joined to a table it does not reference?** The prototype.

**The gate is `crates/ft-server/src/isolation/joins.rs`, and it is the one
that decides.** This file is where the rule was worked out and where its
measurements live; that one runs on every pull request, holds the allowlist
with teeth, and pins the second bucket. Two copies of one rule can drift, and
saying so is not a fix — what stops it mattering is that only one of them can
fail a build. **If the two disagree, the Rust one is right by definition.**

Kept for two things a test is bad at: running against a *live* schema without
a test harness, and being read start to finish by whoever is changing the
rule. Everything below the catalogue parsing is the same decision tree, in the
same order, with the same buckets.

## The defect it looks for

`principals.id` and `users.id` hold equal values on every installation that
exists, and both are `text`. So a query can join one where the other was meant
and be correct by coincidence. One such join was in the product for months:

    invitations::outstanding
      LEFT JOIN users u ON u.id = i.invited_by      -- references principals

It is right while the two ids coincide. Once an administrator of a second
organisation can invite somebody, `invited_by` is a principal id that is no
`users` row, the LEFT JOIN yields null, and the Invitations list shows an
outstanding invitation from nobody. No error — a blank name.

**A newtype would not catch this.** There is no parameter and no function
signature in the defect: it is two table names inside a SQL string. And a grep
only finds the shapes you think to look for — this one was found by searching
for the join rather than for the column, and the two mirror-image instances in
`access::filed_under` were found by neither, because the column is called
`user_id` and `added_by`.

## How it decides

For every `JOIN <t> <a> ON <x>.<c1> = <y>.<c2>` in the crate's SQL, where one
side is the joined table's primary key and the other declares a foreign key,
the join lands iff **every row of the referenced table is also a row of the
joined table**. That is a subset question the catalogue can answer:

  * same table — fine;
  * `FK(referenced.id) == joined` — fine, and reported separately, because it
    lands *only while that foreign key exists*. That bucket is the hazard list
    for the release that drops `users_are_principals`;
  * otherwise — flagged. It may still be intentional: a `LEFT JOIN` that is
    meant to miss, or a `WHERE` that narrows the subject kind. Those want an
    allowlist with a written reason each, in `DELIBERATELY_UNGUARDED`'s shape.

**The direction matters and getting it wrong makes the check useless.**
`users.id` references `principals(id)`, so every user id is a principal id —
but not every principal id is a user id, and that asymmetry *is* the defect.
An earlier version treated "both columns reference the same table" as safe and
reported nothing at all.

## The trap this tool nearly shipped with

**A detector is only trustworthy once it has been shown to find something you
already knew was there.** The first version of the subset rule treated "both
columns reference the same table" as safe. That is wrong by direction —
`users.id` references `principals(id)`, so `invitations.invited_by` and
`users.id` both reference `principals`, and the rule declared the known defect
legitimate. It reported **zero findings on a tree containing the defect it was
written for**: worthless, and reassuring, which is the worst pair.

It was caught only because `invitations::outstanding` was already known. So:
every change to the rules below is checked against that known positive first,
and if the tool ever reports nothing at all, that is the first thing to doubt.

**It then happened a second time, from the other end.** The catalogue query
named tables as `conrelid::regclass::text`, which is the obvious spelling and
renders `audit_demo.users` outside the search path. Nothing matched the bare
names parsed from the SQL, every join was skipped as unresolvable, and the
output was again a confident zero. Two different causes, one symptom, and the
same known positive caught both.

`tools/mutation/signin_policy.py` lists five traps that have cost this
repository a day each. This is the sixth, and it is the one specific to a
*static* check rather than to a harness: a test that cannot fail announces
itself by failing, and a detector that finds nothing announces itself by
finding nothing.

## What it found, and its limits

Run against the tree that added `principals.user_id`: **4 flagged** — the real
defect, two intentional joins, and one duplicate in a test — and **3 in the
declared-chain bucket**, which is the step-3 list.

It skips what it cannot judge rather than guessing, and says how many: joins
where the joined column is not a primary key, where the other column declares
no foreign key (`secrets.owner`, view columns), and where an alias cannot be
resolved. The alias parser understands this codebase's consistent
`FROM <table> <alias>` style and nothing more general.

    just audit-joins

**It is not wired into CI, and the port is why it does not need to be.**
`backend-ci.yml` has no Python step and no `psql` on the runner — the postgres
it uses is a service container — and no mutation harness here runs in CI
either. Wiring *this* would have meant adding both, where the repository
already had a pattern for a catalogue-driven check that needs neither:
`isolation::rls` and `isolation::inventory` are Rust tests that ask
`pg_constraint` and `pg_attribute` directly and already run on every pull
request. `isolation::joins` is this rule in that shape.

**One thing it gained in the port, and it is the thing this file cannot
have.** `invitations::outstanding` was fixed before the port, so the live scan
now reports **zero** findings on a healthy tree — which is also exactly what a
broken scanner reports, and this rule has already produced a confident zero
twice from two different causes. So the Rust copy carries a synthetic
catalogue holding the historic join and asserts the rule still flags it, plus
a floor on how many joins the scan judged at all. Run this one and you have to
remember that; run that one and it remembers for you.
"""
import re, pathlib, collections

# The catalogue, on stdin or in a file named as the first argument. `just
# audit-joins` runs the query and pipes it in; the query is in that recipe so
# there is one copy of it.
import sys
_src = pathlib.Path(sys.argv[1]).read_text() if len(sys.argv) > 1 else sys.stdin.read()
if not _src.strip():
    sys.exit("no catalogue on stdin. Run `just audit-joins`, or pass a file "
             "built by the query in that recipe.")

FK, PK, VIEWS = {}, collections.defaultdict(set), set()
for line in _src.splitlines():
    kind, *rest = line.split("|")
    if kind == "FK": FK[(rest[0], rest[1])] = rest[2]
    elif kind == "PK": PK[rest[0]].add(rest[1])
    elif kind == "VIEW": VIEWS.add(rest[0])

ROOT = pathlib.Path("crates/ft-server/src")

# **Joins that are flagged and are meant to be**, in `DELIBERATELY_UNGUARDED`'s
# shape: one written reason each, and anything not on this list is a finding.
#
# A flagged join is not automatically a defect. The rule asks whether the join
# is *guaranteed* to land, and a join that may legitimately miss — a `LEFT
# JOIN` that is meant to, or one narrowed by a `WHERE` the rule cannot see —
# is correct and still flagged.
ALLOWED = {
    # `grants.subject_id` is a principal; this join is the one that resolves
    # the *team* ones, and `WHERE g.subject_kind = 'team'` beside it is what
    # makes a miss impossible. The rule cannot see a `WHERE`.
    ("access.rs", "teams", "id", "subject_id"),
    ("upgrade.rs", "teams", "id", "subject_id"),
    # Not every workspace has a limit policy, and this join is meant to miss
    # when there is none.
    ("api/accounts.rs", "workspace_limit_policies", "workspace_id", "workspace_id"),
}
# `FROM t a` / `JOIN t a`, this codebase's consistent style.
DECL = re.compile(r'\b(?:FROM|JOIN)\s+([a-z_]+)\s+(?:AS\s+)?([a-z_]{1,3})\b', re.I)
JOIN = re.compile(
    r'\b(?:LEFT\s+|RIGHT\s+|INNER\s+|FULL\s+|CROSS\s+)?(?:OUTER\s+)?JOIN\s+([a-z_]+)\s+(?:AS\s+)?([a-z_]{1,3})\s+ON\s+'
    r'\(*\s*([a-z_]{1,3})\.([a-z_]+)\s*=\s*([a-z_]{1,3})\.([a-z_]+)', re.I)

findings, guaranteed, skipped = [], [], collections.Counter()
for f in sorted(ROOT.rglob("*.rs")):
    raw = f.read_text()
    lines = raw.splitlines()
    # Flatten each line's continuation so a join clause split over two lines is
    # seen whole. Crude but this codebase wraps mid-clause constantly.
    blob = " ".join(l.strip().rstrip('\\').strip('"') for l in lines)
    # alias -> table, over the whole file. Collisions are possible; counted.
    for m in JOIN.finditer(blob):
        jt, ja, a1, c1, a2, c2 = (x.lower() for x in m.groups())
        # **Aliases resolved from the statement, not the file.** `a` is
        # `agent_accounts` in one query and `artifacts` in the next, so a
        # file-wide map makes every short alias ambiguous and skips the join.
        # The window is the text just before this join, which is where its own
        # `FROM`/`JOIN` declarations are.
        window = blob[max(0, m.start() - 700):m.end()]
        alias = {}
        for t, a in DECL.findall(window):
            alias.setdefault(a.lower(), set()).add(t.lower())
        alias.setdefault(ja, set()).add(jt)
        # Work out which side is the joined table and which is the other.
        for (side_a, side_c, other_a, other_c) in ((a1, c1, a2, c2), (a2, c2, a1, c1)):
            if side_a != ja: continue
            if side_c not in PK.get(jt, ()):      # not the joined table's PK
                skipped["joined column is not the table's primary key"] += 1
                continue
            others = alias.get(other_a, set())
            if len(others) != 1:
                skipped["alias is ambiguous or unresolved"] += 1
                continue
            ot = next(iter(others))
            if ot in VIEWS or jt in VIEWS:
                skipped["a view has no foreign keys to check"] += 1
                continue
            refs = FK.get((ot, other_c))
            if refs is None:
                skipped["the other column declares no foreign key"] += 1
                continue
            if refs == jt:
                continue
            # **Both sides pointing at the same table is an ordinary join.**
            # `workspace_limit_policies.workspace_id` is its own primary key
            # *and* a reference to `workspaces`, so joining it to
            # `sessions.workspace_id` is correct.
            # **Follow the chain, and the direction matters.** The join is
            # guaranteed a row when every key of the *referenced* table is also
            # a key of the joined one — `teams.id` references `principals(id)`,
            # so a `teams`-referencing column joined to `principals.id` always
            # lands. The reverse is not true: `users.id` references
            # `principals(id)` as well, so every user id is a principal id —
            # but not every principal id is a user id, and that is the whole
            # defect.
            if FK.get((refs, "id")) == jt:
                guaranteed.append(
                    f"{f.relative_to(ROOT)}: JOIN {jt} ON {ja}.{side_c} = {other_a}.{other_c}"
                    f"   ← {ot}.{other_c} references {refs}; {refs}.id references {jt}, so this "
                    f"lands only while that holds")
                continue
            if (str(f.relative_to(ROOT)), jt, side_c, other_c) in ALLOWED:
                skipped["on the allowlist, with a reason"] += 1
                continue
            findings.append(f"{f.relative_to(ROOT)}: JOIN {jt} ON {ja}.{side_c} = {other_a}.{other_c}"
                            f"   ← {ot}.{other_c} references {refs}, and nothing guarantees a {jt} row")

print(f"=== {len(findings)} finding(s) ===")
for x in sorted(set(findings)): print("  " + x)
print(f"\n=== {len(set(guaranteed))} join(s) that land only because of a declared chain ===")
for x in sorted(set(guaranteed)): print("  " + x)
print("\n=== why joins were skipped ===")
for k, v in skipped.most_common(): print(f"  {v:5d}  {k}")



