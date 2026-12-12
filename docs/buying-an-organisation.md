# Buying an organisation

How money reaches Firetower, which half does what, and the two things
that are not built.

## The sequence

Four calls, in `Gate`'s chain, on the `.first` card. Nothing is charged
until the third screen hands somebody to the payment provider.

| | what it writes | where the person is |
|---|---|---|
| **1 Your organisation** | the organisation, the membership making the caller its administrator, and — at Firetower Cloud — one customer at the payment provider. **Nothing charged** | here |
| **2 Seats** | nothing. Held in `BuyOrganisation` until the hand-off | here |
| **3 Add a card** | nothing on this side | → the provider's own page |
| **the return** | the subscription, recorded | here |

`POST /api/v1/organizations/for-me` ·
`POST /api/v1/organizations/{orgId}/checkout-session` ·
`POST /api/v1/organizations/{orgId}/subscription`, and a `GET` of the
last for reading it back. All four are in `api::selling`, session-authed
here and credentialed on the way out over `FIRETOWER_TO_CLOUD_TOKEN`.

## Which call takes the money, and why it is not the one you would guess

**The hosted page does.** The approved onboarding artifact drew Checkout
in *setup* mode — storing a card, with the control plane charging
afterwards — and Stripe refuses two of the options the product owner
settled in that mode:

```
You can not pass `allow_promotion_codes` in `setup` mode.
You cannot set `automatic_tax[enabled]=true` in `setup` mode.
```

So the page subscribes, and the return **adopts** what it made rather
than creating a second subscription. Everything else about the
artifact's sequence is unchanged.

Two consequences worth holding on to:

- **The page collects the billing address and the tax id**, which is why
  there is no company-details screen in this product and why nobody
  should build one.
- **The invariant inverts.** #34 requires that either the money moved or
  nothing exists; a hosted page holds that by construction, because a
  session whose card is refused does not complete. What replaces the
  other half is *we must converge on having recorded it*, which is what
  the adoption step on `POST .../subscription` is for.

## What is not built

**Webhook reconciliation.** Somebody who pays and then closes the tab is
charged and unrecorded: the return call is the only thing that writes
the subscription down. `checkout.session.completed` and
`customer.subscription.created` are what would close it, and
`organisations::by_stripe_customer` already resolves customer →
organisation on the Firetower Cloud side.

**Resuming.** Abandoning after step 1 leaves an organisation with no
subscription, and `Gate` sends its administrator into the product rather
than back to step 2. The artifact's ticket 5 — one field on `/auth/me`
— is what fixes it.

Neither is a corner. Both are the ordinary way a purchase goes wrong,
and they are written here rather than discovered.

## What a self-hoster sees, which is nothing

`api::selling::router_for` mounts no route without a `Selling`, and
`billing::cloud::Selling::from_env` answers `None` unless **both**
`FIRETOWER_CLOUD_URL` and `FIRETOWER_TO_CLOUD_TOKEN` are set. So the
four paths are a **404** rather than a refusal — there is no feature
here to be told you do not have — and start-up says nothing at all.

The client never asks either. `/bootstrap` answers `billingUrl: null`
and `Gate` draws the no-organisation door with no button, at `/` and at
both of the flow's own addresses.

Two mechanisms, and they are held to agreeing: a deployment with
`FIRETOWER_BILLING_URL` set and no Firetower Cloud to sell through
**refuses to start**. It would draw the flow and 404 at the first thing
somebody presses, which is `billing::copy::signup_has_no_door`'s
incident one door along.

## `billingUrl` is a flag now, not an address

It was both: the control on the no-organisation door opened it in a
browser. Nothing opens it any more — the control routes to step 1 on
this surface — and `paidOn(site)` and `siteOf()` are deleted rather than
reworded, because *You pay for it on firetower.com.* stopped being true.

The value is still a URL because `/bootstrap` answers one and clients
read it as the one flag that says this deployment sells organisations.
