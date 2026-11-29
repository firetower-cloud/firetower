# Authentication and authorization audit

Audit baseline: `6a1330a5c95442354ed8dd8443da633620b1b8bf`. Threat model: one public container/database per customer organization; hostile internet clients and hostile ordinary organization members. Scope: authentication and resource authorization only, including requested artifact path containment and updater provenance checks. No product code changes.

## Work plan and status

- [x] Enumerate source registration, compare OpenAPI, commit inventory.
- [ ] Trace access checks through handlers and storage; record reproducible findings.
- [ ] Finalize exposure blockers and commit report.

## 1. Executive summary

**Inventory checkpoint, not a completed assessment.** All 230 registered API operations match the committed OpenAPI method/path pairs. They are wrapped by the common gate, with three explicit entry exceptions. Seven additional server route/middleware surfaces and five updater operations are included below. Ownership and mode-specific bypass analysis is in progress. Do not use this checkpoint as approval for public exposure.

## 2. Findings table

Pending verification in the next pass.

## 3. Findings and reproduction sequences

Pending verification. Initial leads: `FIRETOWER_AUTH=none` with proxy configuration may fall back to an open principal; legacy SSE event feed appears to omit resource filtering; terminal lifetime does not appear tied to session-token revocation. These are not yet ranked at this checkpoint.

## 4. Complete route inventory

Counts: **230 registered API method/path pairs + 7 extra server dispatch surfaces = 237 server entries; 5 updater entries; 242 total**. Each GET also has Axum's implicit HEAD handling, unless the middleware/handler refuses it; these aliases are not double-counted. ANY means a catch-all dispatch surface, not an assertion every method succeeds. CORS OPTIONS is counted once as a middleware surface. Host-based dispatch takes precedence over API path matching. This explicitly includes dynamic wildcard files rather than trying to enumerate every file name.

Source authority: `lib.rs::build_router`, `preview_first`, `posters`, `operational`, and `api.rs::router`. Every `routes!(...)` registration was matched to its source `#[utoipa::path]`; 230 matched, zero unregistered annotations and zero method/path differences from `api/openapi.json`. No source-only ordinary JSON routes found. Authentication classifications here describe normal password mode; the proxy/open-mode analysis applies separately to all gate-protected rows. At this checkpoint all authentication surfaces are classified; ownership checks are pending.

| Method | Path | Auth required? / classification | Ownership check present? | Notes |
| --- | --- | --- | --- | --- |
| GET | `/api/v1/bootstrap` | No — by design | Pending | Ownership review pending; crates/ft-server/src/api.rs:238; `bootstrap`; public metadata |
| GET | `/api/v1/colleagues` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/access.rs:129; `list_colleagues` |
| GET | `/api/v1/teams` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/access.rs:170; `list_teams` |
| POST | `/api/v1/teams` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/access.rs:182; `create_team` |
| PATCH | `/api/v1/teams/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/access.rs:202; `rename_team` |
| DELETE | `/api/v1/teams/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/access.rs:224; `delete_team` |
| GET | `/api/v1/teams/{id}/members` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/access.rs:245; `list_team_members` |
| PUT | `/api/v1/teams/{id}/members/{person}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/access.rs:270; `add_team_member` |
| DELETE | `/api/v1/teams/{id}/members/{person}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/access.rs:285; `remove_team_member` |
| GET | `/api/v1/directories` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/access.rs:337; `list_directories` |
| POST | `/api/v1/directories` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/access.rs:357; `create_directory` |
| PATCH | `/api/v1/directories/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/access.rs:400; `rename_directory` |
| DELETE | `/api/v1/directories/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/access.rs:422; `delete_directory` |
| GET | `/api/v1/directories/{id}/grants` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/access.rs:462; `list_grants` |
| PUT | `/api/v1/directories/{id}/grants` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/access.rs:481; `set_grant` |
| DELETE | `/api/v1/directories/{id}/grants/{kind}/{subject}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/access.rs:514; `revoke_grant` |
| GET | `/api/v1/directories/{id}/items` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/access.rs:567; `list_items` |
| GET | `/api/v1/access` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/access.rs:731; `access_of` |
| PUT | `/api/v1/access/exception` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/access.rs:827; `set_exception` |
| DELETE | `/api/v1/access/exception` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/access.rs:853; `drop_exception` |
| PUT | `/api/v1/directories/{id}/items` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/access.rs:903; `file_items` |
| DELETE | `/api/v1/directories/{id}/items` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/access.rs:946; `unfile_items` |
| GET | `/api/v1/agent-accounts` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/accounts.rs:322; `list_accounts` |
| POST | `/api/v1/agent-accounts` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/accounts.rs:353; `create_account` |
| PUT | `/api/v1/agent-accounts/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/accounts.rs:603; `update_account` |
| GET | `/api/v1/sessions/{id}/account` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/accounts.rs:693; `session_account` |
| POST | `/api/v1/sessions/{id}/account` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/accounts.rs:736; `switch_account` |
| GET | `/api/v1/sessions/{id}/fallback` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/accounts.rs:916; `get_fallback` |
| PUT | `/api/v1/sessions/{id}/fallback` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/accounts.rs:940; `set_fallback` |
| GET | `/api/v1/agent-teams` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/agent_teams.rs:77; `list_agent_teams` |
| POST | `/api/v1/agent-teams` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/agent_teams.rs:94; `create_agent_team` |
| GET | `/api/v1/agent-teams/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/agent_teams.rs:148; `one_agent_team` |
| PUT | `/api/v1/agent-teams/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/agent_teams.rs:167; `update_agent_team` |
| DELETE | `/api/v1/agent-teams/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/agent_teams.rs:200; `delete_agent_team` |
| GET | `/api/v1/agents/{kind}/controls` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/agents.rs:287; `agent_controls` |
| GET | `/api/v1/agents` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/agents.rs:322; `list_agents` |
| PUT | `/api/v1/agents/{kind}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/agents.rs:445; `configure_agent` |
| POST | `/api/v1/agents/{kind}/login` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/agents.rs:567; `sign_agent_in` |
| DELETE | `/api/v1/agents/{kind}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/agents.rs:720; `forget_agent` |
| POST | `/api/v1/agents/{kind}/install` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/agents.rs:766; `install_agent` |
| POST | `/api/v1/agents/{kind}/update` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/agents.rs:884; `update_agent` |
| POST | `/api/v1/agents/check` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/agents.rs:1000; `check_agents` |
| GET | `/api/v1/sessions/{id}/annotations` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/annotations.rs:138; `list_annotations` |
| PUT | `/api/v1/sessions/{id}/annotations` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/annotations.rs:157; `keep_annotation` |
| DELETE | `/api/v1/sessions/{id}/annotations` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/annotations.rs:196; `drop_annotations` |
| POST | `/api/v1/sessions/{id}/annotations/send` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/annotations.rs:220; `send_annotations` |
| GET | `/api/v1/artifacts` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/artifacts.rs:76; `list_artifacts` |
| GET | `/api/v1/artifacts/{id}/address` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/artifacts.rs:99; `artifact_address` |
| PATCH | `/api/v1/artifacts/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/artifacts.rs:166; `rename_artifact` |
| DELETE | `/api/v1/artifacts/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/artifacts.rs:212; `delete_artifact` |
| POST | `/api/v1/sessions/{id}/artifacts` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/artifacts.rs:264; `publish_artifact` |
| POST | `/api/v1/sessions/{id}/mention` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/artifacts.rs:597; `mention_artifact` |
| PUT | `/api/v1/artifact-versions/{id}/poster` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/artifacts.rs:691; `put_artifact_poster` |
| GET | `/api/v1/sessions/{id}/artifacts` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/artifacts.rs:757; `session_artifact_folders` |
| GET | `/api/v1/artifacts/{id}/download` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/artifacts.rs:846; `download_artifact` |
| POST | `/api/v1/auth/login` | No — by design | Pending | Ownership review pending; crates/ft-server/src/api/auth.rs:73; `login`; password verification |
| POST | `/api/v1/auth/logout` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/auth.rs:115; `logout` |
| GET | `/api/v1/auth/me` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/auth.rs:132; `me` |
| POST | `/api/v1/auth/password` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/auth.rs:150; `change_password` |
| PUT | `/api/v1/auth/email` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/auth.rs:201; `change_email` |
| GET | `/api/v1/connectors/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/connectors.rs:85; `connector_state` |
| POST | `/api/v1/connectors/{id}/connect` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/connectors.rs:171; `connect` |
| GET | `/api/v1/connectors/callback` | No — by design | Pending | Ownership review pending; crates/ft-server/src/api/connectors.rs:228; `connector_callback`; one-use OAuth state |
| DELETE | `/api/v1/connectors/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/connectors.rs:325; `disconnect` |
| POST | `/api/v1/connectors/from-url` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/connectors.rs:647; `probe_url` |
| POST | `/api/v1/connectors/add` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/connectors.rs:718; `add_from_url` |
| PUT | `/api/v1/connectors/{id}/client` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/connectors.rs:946; `set_client` |
| GET | `/api/v1/consumption` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/consumption.rs:90; `consumption` |
| GET | `/api/v1/sessions/{id}/conversation` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/conversation.rs:228; `get_conversation` |
| GET | `/api/v1/sessions/{id}/conversation/stream` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/conversation.rs:687; `stream_conversation` |
| POST | `/api/v1/sessions/{id}/turn` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/conversation.rs:759; `send_turn` |
| POST | `/api/v1/sessions/{id}/interrupt` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/conversation.rs:820; `interrupt_session` |
| POST | `/api/v1/sessions/{id}/answer` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/conversation.rs:855; `answer_request` |
| GET | `/api/v1/sessions/{id}/controls` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/conversation.rs:891; `session_controls` |
| POST | `/api/v1/sessions/{id}/controls` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/conversation.rs:916; `choose_control` |
| POST | `/api/v1/sessions/{id}/attach` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/conversation.rs:1027; `attach_file` |
| GET | `/api/v1/events` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/events.rs:33; `list_events` |
| GET | `/api/v1/events/stream` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/events.rs:66; `stream_events` |
| GET | `/api/v1/sessions/{id}/preview` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/forwards.rs:53; `preview_address` |
| GET | `/api/v1/sessions/{id}/forwards` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/forwards.rs:162; `list_forwards` |
| POST | `/api/v1/sessions/{id}/forwards` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/forwards.rs:187; `create_forward` |
| DELETE | `/api/v1/sessions/{id}/forwards/{port}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/forwards.rs:230; `delete_forward` |
| POST | `/api/v1/hosts` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/hosts.rs:42; `create_host` |
| PATCH | `/api/v1/hosts/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/hosts.rs:236; `rename_host` |
| POST | `/api/v1/hosts/{id}/drain` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/hosts.rs:297; `drain_host` |
| DELETE | `/api/v1/hosts/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/hosts.rs:338; `delete_host` |
| GET | `/api/v1/hosts/retired` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/hosts.rs:483; `retired_hosts` |
| GET | `/api/v1/hosts` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/hosts.rs:506; `list_hosts` |
| POST | `/api/v1/hosts/{id}/worker` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/hosts.rs:566; `install_worker` |
| POST | `/api/v1/hosts/{id}/connect` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/hosts.rs:617; `connect_host` |
| GET | `/api/v1/ssh-key` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/hosts.rs:788; `ssh_key` |
| POST | `/api/v1/hosts/probe` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/hosts.rs:829; `probe_host` |
| GET | `/api/v1/hosts/{id}/readiness` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/hosts.rs:893; `host_readiness` |
| GET | `/api/v1/library` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/library.rs:21; `list_library` |
| POST | `/api/v1/library/switch` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/library.rs:37; `switch_item` |
| GET | `/api/v1/connectors/{id}/tools` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/library.rs:73; `connector_tools` |
| GET | `/api/v1/marketplaces` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/marketplaces.rs:66; `list_marketplaces` |
| POST | `/api/v1/marketplaces` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/marketplaces.rs:86; `add_marketplace` |
| POST | `/api/v1/marketplaces/{id}/refresh` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/marketplaces.rs:117; `refresh_marketplace` |
| DELETE | `/api/v1/marketplaces/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/marketplaces.rs:137; `remove_marketplace` |
| GET | `/api/v1/marketplaces/entries` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/marketplaces.rs:157; `list_entries` |
| POST | `/api/v1/marketplaces/{id}/entries/{slug}/install` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/marketplaces.rs:219; `install_entry` |
| GET | `/api/v1/marketplaces/{id}/entries/{slug}/preview` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/marketplaces.rs:423; `preview_entry` |
| GET | `/api/v1/providers/{id}/identity` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/providers.rs:126; `get_identity` |
| PUT | `/api/v1/providers/{id}/identity` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/providers.rs:187; `set_identity` |
| DELETE | `/api/v1/providers/{id}/identity` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/providers.rs:236; `clear_identity` |
| GET | `/api/v1/providers` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/providers.rs:310; `list_providers` |
| GET | `/api/v1/provider-kinds` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/providers.rs:330; `list_kinds` |
| POST | `/api/v1/providers/probe` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/providers.rs:392; `probe_provider` |
| POST | `/api/v1/providers` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/providers.rs:659; `create_provider` |
| PATCH | `/api/v1/providers/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/providers.rs:784; `update_provider` |
| DELETE | `/api/v1/providers/{id}/connection` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/providers.rs:868; `delete_provider` |
| POST | `/api/v1/providers/{id}/authorize` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/providers.rs:924; `authorize_provider` |
| PUT | `/api/v1/providers/{id}/token` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/providers.rs:1068; `set_provider_token` |
| DELETE | `/api/v1/providers/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/providers.rs:1133; `disconnect_provider` |
| GET | `/api/v1/providers/{id}/repos` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/providers.rs:1161; `list_provider_repos` |
| POST | `/api/v1/providers/{id}/client-id` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/providers.rs:1225; `set_client_id` |
| GET | `/api/v1/repos` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/repos.rs:63; `list_repos` |
| PATCH | `/api/v1/repos/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/repos.rs:113; `update_repo` |
| GET | `/api/v1/repos/{id}/env` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/repos.rs:168; `list_repo_env` |
| PUT | `/api/v1/repos/{id}/env` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/repos.rs:227; `put_repo_env` |
| DELETE | `/api/v1/repos/{id}/env/{name}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/repos.rs:302; `remove_repo_env` |
| POST | `/api/v1/repos/probe` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/repos.rs:602; `probe_repo` |
| POST | `/api/v1/repos` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/repos.rs:657; `create_repo` |
| GET | `/api/v1/repos/{id}/branches` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/repos.rs:784; `repo_branches` |
| DELETE | `/api/v1/repos/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/repos.rs:863; `delete_repo` |
| GET | `/api/v1/roles` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/roles.rs:141; `list_roles` |
| POST | `/api/v1/roles` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/roles.rs:155; `create_role` |
| PUT | `/api/v1/roles/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/roles.rs:223; `update_role` |
| PUT | `/api/v1/roles/{id}/default` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/roles.rs:266; `set_default_role` |
| DELETE | `/api/v1/roles/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/roles.rs:289; `delete_role` |
| GET | `/api/v1/roles/{id}/export` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/roles.rs:583; `export_role` |
| POST | `/api/v1/roles/import/plan` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/roles.rs:704; `plan_role_import` |
| GET | `/api/v1/roles/import/limits` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/roles.rs:735; `role_import_limits` |
| POST | `/api/v1/roles/import/apply` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/roles.rs:773; `apply_role_import` |
| GET | `/api/v1/schedules` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/schedules.rs:186; `list_schedules` |
| POST | `/api/v1/schedules` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/schedules.rs:218; `create_schedule` |
| GET | `/api/v1/schedules/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/schedules.rs:749; `one_schedule` |
| PATCH | `/api/v1/schedules/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/schedules.rs:770; `update_schedule` |
| POST | `/api/v1/schedules/{id}/approve` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/schedules.rs:805; `approve_schedule` |
| POST | `/api/v1/schedules/{id}/pause` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/schedules.rs:951; `pause_schedule` |
| POST | `/api/v1/schedules/{id}/resume` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/schedules.rs:976; `resume_schedule` |
| POST | `/api/v1/schedules/{id}/run` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/schedules.rs:1028; `run_schedule_now` |
| DELETE | `/api/v1/schedules/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/schedules.rs:1072; `delete_schedule` |
| GET | `/api/v1/schedules/{id}/runs` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/schedules.rs:1088; `schedule_runs` |
| GET | `/api/v1/schedule-runs` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/schedules.rs:1111; `all_runs` |
| POST | `/api/v1/schedules/cadence` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/schedules.rs:1141; `read_cadence` |
| GET | `/api/v1/secrets` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/secrets.rs:81; `list_secrets` |
| POST | `/api/v1/secrets/{scope}/{name}/reveal` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/secrets.rs:249; `reveal_secret` |
| PUT | `/api/v1/secrets/{scope}/{name}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/secrets.rs:292; `replace_secret` |
| DELETE | `/api/v1/secrets/{scope}/{name}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/secrets.rs:340; `remove_secret` |
| GET | `/api/v1/sessions` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/sessions.rs:115; `list_sessions` |
| POST | `/api/v1/sessions/token-usage` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/sessions.rs:158; `token_usage` |
| POST | `/api/v1/sessions/end-all` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/sessions.rs:195; `end_all_sessions` |
| GET | `/api/v1/sessions/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/sessions.rs:307; `get_session` |
| GET | `/api/v1/sessions/{id}/persona` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/sessions.rs:344; `session_persona` |
| POST | `/api/v1/sessions` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/sessions.rs:375; `create_session` |
| POST | `/api/v1/sessions/{id}/relaunch` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/sessions.rs:1503; `relaunch_session` |
| DELETE | `/api/v1/sessions/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/sessions.rs:2317; `destroy_session` |
| GET | `/api/v1/sessions/{id}/files` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/sessions.rs:2680; `list_files` |
| GET | `/api/v1/sessions/{id}/files/search` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/sessions.rs:2712; `find_files` |
| GET | `/api/v1/sessions/{id}/file` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/sessions.rs:2748; `download_file` |
| GET | `/api/v1/sessions/{id}/archive` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/sessions.rs:2805; `download_archive` |
| PATCH | `/api/v1/sessions/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/sessions.rs:3114; `rename_session` |
| PATCH | `/api/v1/sessions/{id}/share` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/sessions.rs:3199; `set_share` |
| POST | `/api/v1/sessions/{id}/stop` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/sessions.rs:3259; `stop_session` |
| POST | `/api/v1/sessions/{id}/push` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/sessions.rs:3292; `push_session` |
| POST | `/api/v1/sessions/{id}/commit` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/sessions.rs:3394; `commit_session` |
| POST | `/api/v1/sessions/{id}/describe` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/sessions.rs:3784; `describe_session` |
| POST | `/api/v1/sessions/{id}/repos` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/sessions.rs:3941; `add_repo` |
| GET | `/api/v1/sessions/{id}/work` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/sessions.rs:4078; `session_work` |
| GET | `/api/v1/sessions/{id}/diff` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/sessions.rs:4267; `session_diff` |
| POST | `/api/v1/sessions/{id}/pull-request` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/sessions.rs:4387; `open_pull_request` |
| GET | `/api/v1/setup` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/setup.rs:69; `setup_state` |
| POST | `/api/v1/setup/complete` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/setup.rs:89; `complete_setup` |
| POST | `/api/v1/setup/organization` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/setup.rs:100; `name_organization` |
| GET | `/api/v1/skills` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/skills.rs:45; `list_skills` |
| POST | `/api/v1/skills` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/skills.rs:59; `create_skill` |
| POST | `/api/v1/skills/match` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/skills.rs:129; `match_skills` |
| PATCH | `/api/v1/skills/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/skills.rs:151; `rename_skill` |
| DELETE | `/api/v1/skills/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/skills.rs:210; `delete_skill` |
| GET | `/api/v1/skills/{id}/detail` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/skills.rs:249; `skill_detail` |
| GET | `/api/v1/skills/{id}/versions` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/skills.rs:268; `list_versions` |
| POST | `/api/v1/skills/{id}/versions` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/skills.rs:282; `add_version` |
| GET | `/api/v1/skills/{id}/review` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/skills.rs:343; `review_skill` |
| POST | `/api/v1/skills/{id}/approve` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/skills.rs:362; `approve_skill` |
| POST | `/api/v1/skills/{id}/discard` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/skills.rs:392; `discard_skill` |
| PUT | `/api/v1/skills/{id}/default` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/skills.rs:419; `set_default` |
| PUT | `/api/v1/repos/{id}/skill-defaults` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/skills.rs:504; `set_repo_defaults` |
| GET | `/api/v1/sessions/{id}/skills` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/skills.rs:575; `session_skills` |
| PUT | `/api/v1/sessions/{id}/skills` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/skills.rs:598; `choose_skills` |
| POST | `/api/v1/directories/{id}/skills/collisions` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/skills.rs:748; `skill_collisions` |
| POST | `/api/v1/directories/{id}/skills` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/skills.rs:796; `share_skills` |
| GET | `/api/v1/skills/{id}/inside` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/skills.rs:923; `skill_inside` |
| GET | `/api/v1/stream` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/stream.rs:162; `stream` |
| GET | `/api/v1/tasks` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/tasks.rs:180; `list_tasks` |
| GET | `/api/v1/tasks/one` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/tasks.rs:267; `get_task` |
| GET | `/api/v1/telemetry/pending` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/telemetry.rs:81; `pending` |
| POST | `/api/v1/telemetry/delivered` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/telemetry.rs:139; `delivered` |
| GET | `/api/v1/telemetry/preview` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/telemetry.rs:175; `preview` |
| GET | `/api/v1/telemetry/settings` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/telemetry.rs:212; `telemetry_settings` |
| PUT | `/api/v1/telemetry/settings` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/telemetry.rs:230; `set_telemetry_settings` |
| GET | `/api/v1/sessions/{id}/pty` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/terminal.rs:26; `session_pty` |
| GET | `/api/v1/trackers` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/trackers.rs:92; `list_trackers` |
| PUT | `/api/v1/trackers/{id}/key` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/trackers.rs:172; `set_tracker_key` |
| DELETE | `/api/v1/trackers/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/trackers.rs:232; `disconnect_tracker` |
| GET | `/api/v1/trackers/{id}/scopes` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/trackers.rs:267; `list_tracker_scopes` |
| GET | `/api/v1/updates` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/updates.rs:126; `get_updates` |
| POST | `/api/v1/updates/check` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/updates.rs:139; `check_updates` |
| POST | `/api/v1/updates/plan` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/updates.rs:173; `plan_update` |
| GET | `/api/v1/updates/channel` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/updates.rs:212; `get_channel` |
| POST | `/api/v1/updates/channel/plan` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/updates.rs:246; `plan_channel` |
| POST | `/api/v1/updates/channel` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/updates.rs:311; `switch_channel` |
| POST | `/api/v1/updates/runs` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/updates.rs:412; `create_run` |
| GET | `/api/v1/updates/runs` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/updates.rs:591; `list_runs` |
| GET | `/api/v1/updates/runs/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/updates.rs:610; `get_run` |
| POST | `/api/v1/updates/runs/{id}/cancel` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/updates.rs:630; `cancel_run` |
| POST | `/api/v1/updates/runs/{id}/continue` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/updates.rs:659; `continue_run` |
| POST | `/api/v1/updates/backup` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/updates.rs:691; `back_up_now` |
| PATCH | `/api/v1/organization` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/users.rs:45; `rename_organization` |
| GET | `/api/v1/users` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/users.rs:66; `list_users` |
| POST | `/api/v1/users` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/users.rs:98; `create_user` |
| PATCH | `/api/v1/users/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/users.rs:140; `change_user` |
| POST | `/api/v1/users/{id}/password` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/users.rs:194; `reset_user_password` |
| GET | `/api/v1/users/{id}/reach` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/users.rs:227; `user_reach` |
| POST | `/api/v1/users/{id}/offboard` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/users.rs:279; `offboard_user` |
| DELETE | `/api/v1/users/{id}` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/users.rs:377; `delete_user` |
| GET | `/api/v1/voice` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/voice.rs:120; `voice_state` |
| PUT | `/api/v1/voice/key` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/voice.rs:135; `set_voice_key` |
| POST | `/api/v1/voice/ticket` | Yes — authenticated | Pending | Ownership review pending; crates/ft-server/src/api/voice.rs:216; `voice_ticket` |
| GET | `/healthz` | No — by design | N/A | Liveness; lib.rs::operational |
| GET | `/readyz` | No — by design | N/A | Database readiness; lib.rs::operational |
| GET | `/__firetower/poster/{name}` | No user auth — by design | Capability | Signed artifact poster name; lib.rs::posters |
| ANY | `signed-preview-host/{*path}` | No user auth — by design | Capability | preview_first before router; HTTP and WS proxy |
| ANY | `signed-artifact-host/{*path}` | No user auth — by design | Capability | preview_first before router; storage reader |
| ANY | `/{*fallback}` | No — by design | N/A | Production embedded web shell/assets/redirects; API misses are JSON 404 |
| OPTIONS | `/{*path}` | No — by design | N/A | CORS preflight; outer middleware (preview host dispatch takes precedence) |

### Separate updater listener

| Method | Path | Auth required? / classification | Ownership check present? | Notes |
| --- | --- | --- | --- | --- |
| GET | `/healthz` | No — by design | Service-wide | `ft-updater/src/api.rs`; compose-internal listener |
| GET | `/v1/status` | Yes — service bearer token | Service-wide | `ft-updater/src/api.rs`; compose-internal listener |
| GET | `/v1/deploy` | Yes — service bearer token | Service-wide | `ft-updater/src/api.rs`; compose-internal listener |
| POST | `/v1/jobs` | Yes — service bearer token | Service-wide | `ft-updater/src/api.rs`; compose-internal listener |
| GET | `/v1/jobs/{id}` | Yes — service bearer token | Service-wide | `ft-updater/src/api.rs`; compose-internal listener |

## 5. Safe today only because of the VPN

Pending final pass. Public exposure is not approved by this inventory checkpoint.

## 6. Remediation order

Pending verified findings.
