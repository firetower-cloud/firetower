# Which Hetzner shapes can we actually sell

Measured against the live API on 2026-12-05, by attempting a create for each
shape and deleting it immediately. Every figure here was read from
`/server_types`, not from a web page.

The short version: **the API does not tell you whether a shape can be bought.**
`locations[].available` is `false` for twenty-one shape/location pairs, and
five of the seven we tried in that bucket created immediately. The only
authoritative answer is attempting a create.

## The three answers a create can give

| Attempt | Meaning |
| --- | --- |
| **Created** | In stock, now. |
| `invalid_input` — *unsupported location for server type* | Structural. The SKU is not offered there and will not be. |
| `resource_unavailable` — *error during placement* | Out of stock. Nothing distinguishes it in the catalogue. |

The two refusals are worth telling apart, because one is permanent and one is
a retry. `invalid_input` correlates exactly with `locations[].deprecation`
being set, or with the type not being priced in that location at all.
`resource_unavailable` correlates with nothing in the API.

## What we tried, and what happened

Each one created with `start_after_create: false` and deleted at once, one at
a time.

| Shape | Location | `available` | `deprecation` | Attempted create |
| --- | --- | --- | --- | --- |
| `cpx32` | hel1 | true | null | **created** |
| `cpx02` | hel1 | true | null | **created** |
| `cax11` | hel1 | true | null | **created** |
| `cx23` | hel1 | false | null | **created** |
| `cx33` | hel1 | false | null | **created** |
| `cx43` | hel1 | false | null | **created** |
| `cax21` | hel1 | false | null | **created** |
| `cax31` | hel1 | false | null | **created** |
| `cx53` | hel1, fsn1, nbg1 | false | null | out of stock, all three, twice |
| `cax41` | hel1 | false | null | out of stock, twice |
| `cpx41` | hel1 | false | **set** | unsupported location |
| `cax21` | ash | not priced there | — | unsupported location |

`available: true` was right three times out of three. `available: false` was
wrong five times out of seven. It is a usable hint and not a verdict.

## Is there any reliable orderability signal in the API?

**No.** This is the part worth acting on.

The whole availability surface of `/server_types` is three fields —
`locations[].available`, `locations[].recommended` and
`locations[].deprecation` — and that is all there is:

* `/datacenters`, which used to carry `supported`, `available` and
  `available_for_migration` as three separate arrays, now answers **HTTP 410**
  with `deprecated_api_endpoint: API functionality was removed`. The three
  arrays were flattened into one boolean per location, and the flattening lost
  the distinction between *offered here* and *in stock here*.
* `/locations` carries geography only — city, country, latitude, network zone.
  No availability.
* `/pricing` carries prices, currency and VAT. No availability.

Across all 118 shape/location pairs the three fields take only four
combinations, and `recommended` turns out to mean "hel1" rather than anything
about stock:

| `available` | `recommended` | `deprecation` | pairs |
| --- | --- | --- | --- |
| true | true | null | 14 — every type offered in `hel1` |
| true | false | null | 63 |
| false | false | null | 21 — **the ambiguous bucket** |
| false | false | set | 20 — `cpx11/21/31/41/51`, withdrawn 2025-12-31 |

The ambiguous 21 are exactly the whole `cx` line (`cx23/33/43/53`) and
`cax21/31/41`, in each of `fsn1`, `nbg1` and `hel1`. Of the seven we tried,
five created and two were out of stock. Nothing in the record separates
`cx43` (in stock) from `cx53` (not), and the two failures were persistent
across a retry and identical in all three locations — so this is not a
momentary blip we happened to catch.

### Stock moves within the hour

Not a one-off reading. `cx33` in `hel1`, across 67 minutes of one afternoon,
every attempt a real create:

| UTC | `cx33` in `hel1` |
| --- | --- |
| 19:29 | created |
| 19:50 | created |
| 20:25 | `resource_unavailable` |
| 20:35 | created |
| 20:36 | `resource_unavailable` |

Twice out of stock and back inside an hour, while `locations[].available` sat
at `false` and `deprecation` at `null` throughout — the catalogue said exactly
the same thing at every one of those five moments. Any cache of availability
is stale almost immediately, and a shape that failed a minute ago is worth
trying again.

### What this means for the contract

`InfraDriver::availability()` can only ever be a **hint**, and
`CreateError::OutOfStock` is the only authoritative answer. The best hint the
API supports is:

* `deprecation != null`, or the type not priced in that location → **will
  never be creatable there**. Reliable, and worth filtering on.
* `available == true` → **probably creatable**. Right in every case tried.
* `available == false` with `deprecation == null` → **unknown**. Do not show
  this as unavailable; it is where the cheapest shapes live.

### What this means for the interface

A control plane cannot honestly grey out a shape at pick time. It can grey out
a *withdrawn* shape, because that is knowable, but "none right now" is only
discoverable after somebody has chosen and pressed the button.

That is a worse moment and a different screen, and it has to exist: the create
can fail for stock reasons on any shape, at any time, with the customer
already committed. The useful shape of it is a create that retries across the
shapes of the same size before it reports failure — of the four sizes we sell,
three have more than one x86 shape at that disk size, so a stock failure on
one is usually recoverable without telling the customer anything. Only the
last shape of a size failing is worth a message.

`verify-snapshot.sh` already does this, and it earned its keep on the first
run: asked for an 80 GB machine it tried `cx33`, got `resource_unavailable`,
and came up on `cpx22` with nothing lost but a second. That is the behaviour
to copy.

## Prices and disks, `hel1`, straight from the API

**The API reports this account in USD.** `/pricing` says
`currency: USD, vat_rate: 0.000000`, and `gross` equals `net` for all 118
pairs. Every figure below is dollars. The SKU table has to carry its currency
explicitly, and whoever prices the product needs an FX assumption, because
Hetzner bills this account in dollars and the price list is quoted in euros.

This also explains the `cx53` discrepancy: the API says **$34.99** and the
secondary source said **€29.49**. The ratio is 1.1865, which is the current
dollar/euro rate — they are the same price in two currencies, and no shape in
the catalogue is priced at 29.49 in any location. Worth confirming against an
actual invoice.

| Shape | arch | cores/GB/disk | $/mo | $/hr | `available` | `deprecation` | create |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `cpx02` | x86 | 1/1/**20** | 5.99 | 0.0096 | true | null | created |
| `cx23` | x86 | 2/4/**40** | 6.49 | 0.0104 | false | null | **created** |
| `cax11` | arm | 2/4/40 | 6.99 | 0.0112 | true | null | created |
| `cx33` | x86 | 4/8/**80** | 9.99 | 0.0160 | false | null | **created** |
| `cpx12` | x86 | 1/2/40 | 10.99 | 0.0176 | true | null | — |
| `cax21` | arm | 4/8/80 | 12.49 | 0.0200 | false | null | **created** |
| `cx43` | x86 | 8/16/**160** | 18.49 | 0.0296 | false | null | **created** |
| `cpx22` | x86 | 2/4/80 | 19.49 | 0.0312 | true | null | — |
| `cax31` | arm | 8/16/160 | 24.99 | 0.0400 | false | null | **created** |
| `cx53` | x86 | 16/32/**320** | 34.99 | 0.0561 | false | null | out of stock |
| `cpx32` | x86 | 4/8/160 | 35.49 | 0.0569 | true | null | created |
| `cax41` | arm | 16/32/320 | 48.49 | 0.0777 | false | null | out of stock |
| `cpx42` | x86 | 8/16/320 | 69.49 | 0.1114 | true | null | — |
| `cpx52` | x86 | 12/24/480 | 100.99 | 0.1618 | true | null | — |
| `cpx62` | x86 | 16/32/640 | 129.99 | 0.2083 | true | null | — |

Confirmed from the brief: `cpx32` 4/8/160 at 35.49, `cpx42` 8/16/320 at 69.49
and `cpx62` 16/32/640 at 129.99 are all orderable in `hel1`. `cx33`, `cx43`,
`cx53`, `cax21`, `cax31` and `cax41` do all report `available: false`
everywhere with `deprecation: null` — that part of the brief is accurate. What
is wrong is the conclusion drawn from it.

### The `cx` line is roughly half the price for the same disk

This is the commercial consequence, and it is why the availability flag
mattered:

| Disk | cheapest orderable `cpx` | cheapest **created** `cx` | saving |
| --- | --- | --- | --- |
| 80 GB | `cpx22` 2/4 — $19.49 | `cx33` **4/8** — $9.99 | 49%, and double the machine |
| 160 GB | `cpx32` 4/8 — $35.49 | `cx43` **8/16** — $18.49 | 48%, and double the machine |
| 320 GB | `cpx42` 8/16 — $69.49 | `cx53` 16/32 — $34.99 | 50% — **but out of stock** |
| 640 GB | `cpx62` 16/32 — $129.99 | nothing at 640 | — |

A price list built on the `cpx*2` line because `available: false` was read as
"unbuyable" pays about twice what it needs to for the two middle sizes. The
catch is real, though: `cx53` is the top of that line and is out of stock in
all three locations, so a `cx`-based list has supply risk at the large end and
nothing at all at 640 GB. The honest arrangement is to prefer `cx` and fall
back to `cpx` at create time, which is the same retry the interface needs
anyway.

## US shapes

Confirmed, and the reason is that the lines do not overlap. `cpx02/12/22/32/
42/52/62` are offered in `fsn1`, `nbg1`, `hel1` and `sin` — **not** in `ash`
or `hil`. In the US you must buy the older `cpx11/21/31/41/51` line, which in
Europe was withdrawn on 2025-12-31 and still carries that deprecation.

* `cpx41` is 8/16/**240** against `cpx42`'s 8/16/**320** — different SKU, less
  disk, as the brief says.
* `cpx41` costs **$141.49** in `ash` and `hil` against `cpx42`'s **$69.49** in
  `hel1` — 2.04x. `cpx51` (16/32/360) is **$279.49** against `cpx62`'s
  (16/32/640) $129.99 — 2.15x for less disk. "Roughly 2x" holds.
* The same SKU is far cheaper in Europe where it is still priced — `cpx41` is
  $37.99 in `hel1` — but it cannot be created there, so that figure is not a
  price anyone can pay.

`sin` carries the modern line at about 1.6x `hel1`: `cpx32` $57.99, `cpx42`
$109.99, `cpx62` $202.99.

## A server's location moved to the top level

A server object now carries `location` directly and `datacenter` is `null`.
Read off a live machine in `hel1`:

```json
{ "id": 179231695, "location": { "name": "hel1" }, "datacenter": null }
```

Anything reading `datacenter.location.name` gets `null` and fails to parse a
server that was **created successfully** — so the server exists, is billing,
and the code that made it never learned its id. That happened: a server was
lost this way, and the label was the only thing that could find the orphan.

Two things follow, and they are cheap:

* **Label everything at creation**, in the same request that creates it.
  `build-snapshot.sh` and `verify-snapshot.sh` both do, and both find their
  own leftovers by label selector before they do anything else — which is
  also what makes them safe to re-run. A label is the only handle that
  survives a parse failure.
* **Read `location` at the top level.** None of the scripts here read either
  field off a server, so they do not have the bug; the two places they touch
  `.location` are on `/server_types`, which is a different object with a
  different shape.

## A healthy server can report an `unavailable` image

Retiring a snapshot does not touch the machines already built from it — the
disk is the server's own from the moment it is created. But the server object
keeps a reference to the image it came from, and that reference goes stale:

```json
{
  "id": 179231695,
  "status": "running",
  "image": { "id": 465261292, "status": "unavailable",
             "deleted": "2026-12-06T10:06:53Z" }
}
```

A running, healthy, paid-for machine whose `image.status` is `unavailable`.
Anything that reads `server.image.status` to decide whether a machine is well
will mark the whole fleet sick the first time the image is rebuilt — and the
image is meant to be rebuilt monthly. **Read `server.status`.** The `image`
object on a server is history, not health.

## Re-checking this

Nothing here is stable. Stock moves, and `available` may start meaning
something. The creatable/not-creatable column is the only part that needed a
server, and it costs about a cent a shape:

```sh
export HCLOUD_TOKEN=...
# one at a time, deleted at once
curl -sS -X POST -H "Authorization: Bearer $HCLOUD_TOKEN" \
  -H 'Content-Type: application/json' \
  -d '{"name":"probe","server_type":"cx53","image":"ubuntu-24.04",
       "location":"hel1","start_after_create":false}' \
  https://api.hetzner.cloud/v1/servers
```

Read `.error.code`: absent means created — delete it immediately and account
for the id.
