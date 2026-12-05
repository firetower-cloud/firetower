-- Whether a turn's cost is what the provider billed, or what the agent worked
-- out from a price table it carries.
--
-- Every agent until now could only do the second. They multiply tokens by the
-- rates they were configured with, which is an estimate however good it is: a
-- discount, a cached prefix priced differently, or a model whose rate moved
-- between releases all make it diverge from the invoice. pi is the first one
-- that can report the figure the provider itself returned, and reading those
-- two kinds of number as the same number is how a total nobody can reconcile
-- gets presented as one somebody can.
--
-- Why a boolean beside the amount rather than a second nullable amount, or a
-- meaning folded into `cost_usd` — the same argument `tokens_known` already
-- won, and for the same reason. Every reader sums `cost_usd`. `SUM` skips NULL
-- and so does `COALESCE(...,0)`, so anything expressed by making the amount
-- absent is lost in exactly the queries that read it. A boolean is one more
-- thing to select and impossible to sum by accident.
--
-- Nullable, unlike `tokens_known`, because there are three answers and not two:
-- billed, estimated, and *no amount to qualify*. NULL on every row already
-- here, because no agent that wrote one could report a billed figure, and NULL
-- on any row whose `cost_usd` is itself NULL — an unpriced endpoint has no
-- number for this to be about.
alter table consumption_events
  add column cost_from_provider boolean;

comment on column consumption_events.cost_from_provider is
  'True where cost_usd is what the provider billed, false where the agent estimated it, NULL where there is no amount or the agent did not say.';
