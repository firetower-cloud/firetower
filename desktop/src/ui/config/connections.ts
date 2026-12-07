/**
 * What a connection is, and every word the screens say about one.
 *
 * In one module rather than spread through the components, so the whole set
 * can be read and replaced at once. Every string here comes from the approved
 * prototype and is used verbatim.
 *
 * The kind is derived from the provider and the base URL together, the same
 * way `ft_core::connections::Kind::of` derives it — a provider the harness
 * ships with is a key, the same provider somewhere else is a gateway, and one
 * it has never heard of is a custom endpoint. Derived in both places rather
 * than sent, because it is a reading of two fields and a third field saying
 * the same thing is a third field that can disagree.
 */
import type { Account, AgentView } from "~/api/generated/model";

export type Kind = "subscription" | "API key" | "gateway" | "custom endpoint";

export function kindOf(agent: AgentView | undefined, account: Pick<Account, "provider" | "baseUrl" | "mode">): Kind {
  if (!account.provider) return account.mode === "ApiKey" ? "API key" : "subscription";
  const known = (agent?.providers ?? []).some((p) => p.id === account.provider);
  if (!known) return "custom endpoint";
  return account.baseUrl ? "gateway" : "API key";
}

/** Whether this connection can report what a turn cost. */
export function priced(kind: Kind): boolean {
  return kind !== "custom endpoint";
}

/**
 * The line under a connection's name.
 *
 * An unpriced endpoint says so. A connection that has never been asked what it
 * serves says nothing rather than claiming zero models.
 */
export function connectionNote(agent: AgentView | undefined, account: Account): string {
  const kind = kindOf(agent, account);
  if (!priced(kind)) return UNPRICED_ROW;
  if (account.models) return modelsOnAKey(account.models.length);
  return kind;
}

export const UNPRICED_ROW = "unpriced — tokens only";

export function modelsOnAKey(n: number): string {
  return `${n} models on a key`;
}

export function noProviderMatched(term: string): string {
  return `No provider matched “${term}”. Add it by URL.`;
}

/**
 * The two words the start bar names its first rows with.
 *
 * **Only the start bar.** The Decided block renames these where the harness
 * is chosen; `PlanMenu` and the limits surfaces still say *Account*, because
 * a plan's headroom is a fact about an account rather than about a
 * connection, and renaming a word everywhere is how a vocabulary change
 * becomes a vocabulary muddle.
 */
export const HARNESS = "Harness";
export const CONNECTION = "Connection";
export const CONNECTIONS = "Connections";
export const ADD_A_CONNECTION = "Add a connection";
export const USE_A_CUSTOM_ENDPOINT = "Use a custom endpoint";
export const BASE_URL = "Base URL";
export const SERVED_BY = "Served by";
export const ONLY_HARNESS_WITH_A_BASE_URL = "the only harness that takes a base URL";

/**
 * Why the count on a row is smaller than the provider's own total.
 *
 * Two reductions, and this used to name one. On a real OpenRouter key: 424
 * served, 55 that report no tool-calling, and 73 more rows that are the same
 * model listed again under a variant suffix. Somebody who knows the provider
 * has 424 and reads 296 can account for both from this line.
 *
 * **"the provider says" is what makes it true.** An endpoint that reports
 * nothing about parameters has everything it listed offered: we respect a
 * classification the provider wrote and never invent one. A flatter sentence
 * like *only models that can run commands are offered* would be wrong for
 * every custom endpoint.
 */
export const WHY_FEWER_MODELS =
  "Models the provider says cannot read files or run commands are left out. A model it offers in several variants is listed once.";
export const TEST = "Test";

/* ── the connect form ──────────────────────────────────────────────────
 *
 * Everything the **Add a connection** dialog says, which was written inline in
 * `ConnectAccount.tsx` and therefore reviewable only by reading the component.
 * A manifest that does not contain what the screen renders is worse than none,
 * because it reads as the set when it is a subset. */

/** The `Served by` dropdown before anything is selected. */
export const CHOOSE_A_PROVIDER = "Choose a provider";

/** The search box inside it, which appears when the list is open. */
export const SEARCH_PROVIDERS = "Search providers";

/** The name a custom endpoint's provider is given, as pi will record it. */
export const PROVIDER_NAME = "Provider name";

/**
 * What a provider id may be, beside the label.
 *
 * The rule rather than a refusal: the field lower-cases as you type, so this
 * says what is about to happen instead of correcting you afterwards.
 */
export const PROVIDER_NAME_RULE = "— lower case, no spaces";

/** Placeholders. Venice is the worked example throughout this feature. */
export const A_PROVIDER_ID = "venice";
export const A_BASE_URL = "https://api.venice.ai/api/v1";
export const A_KEY = "API key";
