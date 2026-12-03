-- Why a switch happened, recorded with the switch.
--
-- The menu holds the record of what moved, from where, when, and **why** —
-- and the last of those was never written down. `agent_account_switches` kept
-- the two accounts, the moment and the state; the reason was only ever in the
-- prose of `detail`, which is a sentence for a person and not a field anything
-- can compose from.
--
-- So the prototype's `plan-history` line could not be built: with no `reason`
-- the interface fell through to printing `detail` verbatim, and the one string
-- that says which window filled was unreachable in the product.
--
-- The scope of the window the provider refused on — `five_hour`, `seven_day`,
-- `account` — spelled exactly as `agent_account_limits.scope` spells it, so
-- the same vocabulary that draws a meter draws this. Null for a switch nobody
-- made on account of a limit: a person choosing another plan from the menu is
-- not answering a refusal, and inventing a window for it would be a record of
-- something that did not happen.
alter table agent_account_switches add column reason text;

comment on column agent_account_switches.reason is
  'The window whose refusal caused this switch, as agent_account_limits.scope spells it. NULL when a person switched by hand.';
