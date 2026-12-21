-- Who did a thing in somebody else's conversation.
--
-- Speaking in a session now follows `writer` on its workspace, so a
-- colleague's instruction runs on the owner's subscription, commits under the
-- owner's git identity and reaches connectors as the owner. That is the
-- accepted trade — `docs/multiplayer.md`, "What a writer can now do" — and it
-- is accepted *because* there is a record of who did what. This is the record.
--
-- Not derivable from anything that already exists. The transcript is folded
-- out of the agent's own log, and the log holds what the agent was sent rather
-- than who asked for it; `consumption_events.ran_as` is the owner by
-- definition, because it means whose subscription was spent. Neither can
-- answer "who told it to do that".
create table session_acts (
    id          text primary key,
    session_id  text not null references sessions(id) on delete cascade,
    org_id      text not null references organizations(id) on delete cascade,
    -- Who did it. Kept if they leave, like `repos.added_by`: the fact that
    -- somebody approved a command does not stop being true when their account
    -- goes, and an audit row that erases its subject answers nothing.
    user_id     text references users(id) on delete set null,
    -- `approved`, `interrupted`, `controlled`, `spoke`.
    kind        text not null,
    -- The agent's own id for the call, where there is one. An approval has a
    -- `RequestId` and both ends of the conversation carry it, which is what
    -- lets a resolved prompt be matched back to the person who answered it.
    -- Nothing else does, so this is null for the rest.
    req         text,
    -- What was decided or chosen, as a short word. Not the tool's input: this
    -- says who and what, and the transcript already says the rest.
    detail      text,
    created_at  timestamptz not null default now()
);

-- The two reads this has: everything that happened in one session, and the
-- one row that answers a given prompt.
create index session_acts_by_session on session_acts (session_id, created_at);
create unique index session_acts_by_req on session_acts (session_id, req)
    where req is not null;

comment on table session_acts is
  'Who did what in a session, for conversations with more than one person in them.';

-- **Every org-bearing table is under a policy**, and this one carries
-- `org_id`, so `isolation::rls::every_org_bearing_table_is_under_a_policy`
-- selects it by that column and fails until this exists. The predicate is the
-- one every other such table uses, and it is the whole of what keeps one
-- organisation's audit trail out of another's reads.
alter table session_acts enable row level security;
create policy org_isolation on session_acts
    using (org_id = nullif(current_setting('firetower.org_id', true), ''));
