#!/usr/bin/env python3
"""Every call site of the three predicates, and whether it binds enough.

**The gate is `crates/ft-server/src/isolation/binds.rs`, and it is the one
that decides.** This file is the prototype: it found three defects in a tree
that a hand sweep had declared clean, which is the whole argument for the
port. The Rust copy runs on every pull request, needs no database at all, and
carries a synthetic known-positive this one cannot. **If the two disagree,
the Rust one is right by definition.**

Kept for running over a tree without a test harness — a release branch, a
reviewer's checkout — and for being read start to finish by whoever is
changing the rule.

`access::filed_where`, `filed_within` and `reachable` are the three functions
step 2 gave an `org` parameter, so every site that passes one has to bind one
more than it used to. A wrong `$n` here **compiles** — the SQL is a runtime
string and this crate has no `query!` macros — and fails at run time with
*bind message supplies N parameters, but prepared statement requires M*.

## Two statement shapes, and they need opposite search directions

    sqlx::query(&format!("… {visible}", visible = filed_where(…)))
        .bind(a).bind(b).fetch_one(…)          <- the query is BEFORE

    let sql = format!("… {visible}", visible = filed_where(…));
    sqlx::query(&sql).bind(a).bind(b).fetch_one(…)   <- the query is AFTER

Searching one direction flags the other shape's neighbour and reports
confident nonsense — four correct sites the first time, twenty-nine the
second. So the statement is chosen by **containment**: the span from
`sqlx::query(` to its closing `.fetch_*`/`.execute` that actually encloses
the predicate, and only if none does, the next one after it.

The same mistake as the join audit's direction error, in a different tool on
the same afternoon. Both were caught by reading a flagged site and finding it
correct, which is the only reason to read them.
"""
import re, pathlib

ROOT = pathlib.Path("crates/ft-server/src")
PRED = re.compile(r'\b(filed_where|filed_within|reachable)\s*\(\s*(?:"[^"]*"\s*,\s*)?_?(\w+)\s*,\s*(\w+)\s*,')
QUERY = re.compile(r'sqlx::query(?:_as|_scalar)?(?:::<[^>]*>)?\s*\(')
END = re.compile(r'\.(?:fetch_optional|fetch_one|fetch_all|fetch|execute)\s*\(')
TESTS = re.compile(r'^mod tests \{|^#\[cfg\(test\)\]\nmod tests', re.M)

def spans(src):
    """Every (start_of_query, end_of_chain) in the file."""
    out = []
    for q in QUERY.finditer(src):
        e = END.search(src, q.end())
        if e:
            out.append((q.start(), q.end(), e.start()))
    return out

short, dynamic, odd, built_elsewhere, ok = [], [], [], [], 0
for f in sorted(ROOT.rglob("*.rs")):
    # The Rust gate names the three predicates in prose and in its own
    # fixtures, and has no SQL of its own.
    if str(f.relative_to(ROOT)) == "isolation/binds.rs":
        continue
    src = f.read_text()
    tm = TESTS.search(src)
    tests_from = tm.start() if tm else len(src)
    sp = spans(src)
    for m in PRED.finditer(src):
        name, person, org = m.group(1), m.group(2), m.group(3)
        line = src.count("\n", 0, m.start()) + 1
        where = "test" if m.start() >= tests_from else "product"
        # the span that contains the predicate, else the first one after it
        holding = [s for s in sp if s[0] < m.start() < s[2]]
        if holding:
            q0, q1, e0 = max(holding, key=lambda s: s[0])
        else:
            # **A forward pairing only inside the same function.** A builder
            # — `db::tx_overhead::hosts_for_sql` and two beside it — returns
            # the string and is bound several functions away, so the next
            # `sqlx::query` in the file is somebody else's statement. The
            # boundary is a closing brace at function indentation, which is
            # what rustfmt emits for the end of a free function or a method
            # and never for a block inside one.
            after = [s for s in sp if s[0] > m.end()]
            if not after:
                odd.append(f"{f.relative_to(ROOT)}:{line} {name} — no statement found")
                continue
            q0, q1, e0 = min(after, key=lambda s: s[0])
            between = src[m.start():q0]
            if any(l.rstrip().startswith("}") or
                   (len(l.rstrip()) <= 5 and l.strip() == "}")
                   for l in between.splitlines()):
                built_elsewhere.append(f"{f.relative_to(ROOT)}:{line} {name}")
                continue
        binds = len(re.findall(r'\.bind\(', src[q1:e0]))
        fs = src.rfind("format!", 0, m.start())
        ns = [int(x) for x in re.findall(r'\$(\d+)', src[fs:m.start()] if fs != -1 else "")]
        label = f"{str(f.relative_to(ROOT))+':'+str(line):30} {where:7} {name:12}"
        if not (person.isdigit() and org.isdigit()):
            dynamic.append(f"{label} person={person} org={org} binds={binds}")
            continue
        want = max(ns + [int(person), int(org)])
        if binds < want:
            short.append(f"{label} needs>=${want:<3} binds={binds}")
        else:
            ok += 1

print(f"=== {ok} fine, {len(short)} short, {len(built_elsewhere)} bound elsewhere, "
      f"{len(dynamic)} with computed indices ===")
print("\n--- short ---")
for x in short: print("  " + x)
print("\n--- built in one function, bound in another ---")
for x in built_elsewhere: print("  " + x)
print("\n--- computed indices, read them ---")
for x in dynamic: print("  " + x)
if odd:
    print("\n--- unpaired ---")
    for x in odd: print("  " + x)
