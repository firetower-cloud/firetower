//! What a pi session is connected to, and the file that tells pi about it.
//!
//! Every other harness authenticates as one account against one provider. pi
//! does not: its models span providers, so a connection names *which* provider
//! a key is for, and optionally a base URL to reach it at. Three shapes come
//! out of that pair, and [`Kind`] is the whole of it.
//!
//! **What reaches the worker is the file, not this value.** The control plane
//! turns a connection into `models.json` and sends it as a field of the start
//! frame. It travelled in the session's environment once, and a session's
//! variables reach tmux's command line *twice*: one OpenRouter key's 424
//! models came to 28.5 kB, doubled past a 16 kB budget, and no pi session
//! started at all. A file has no such ceiling, and the file is what pi reads
//! anyway.
//!
//! **The key is not here.** It travels separately, in the variable
//! [`crate::Agent::api_key_var`] names, and the worker takes it out of the
//! environment before pi is started — see `ft_worker::keyserver`. What
//! [`models_json`](Connection::models_json) writes is `apiKey: "!$VAR"`, which
//! is pi running a command and reading its output. Nothing durable holds the
//! key at any point.

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use utoipa::ToSchema;

/// The variable `models.json` interpolates to find the key command.
///
/// Verified against pi v1.8.0: `apiKey` takes `"!command"`, the command string
/// is interpolated for `$NAME` first, and it is then parsed as a POSIX shell
/// word list — `'quoted paths'` arrive as one argument. So the control plane
/// can name a variable without knowing anything about the worker's filesystem,
/// and the worker can point that variable at a script wherever it likes.
///
/// **Anything interpolated into a command string is shell input.** Nothing
/// user-supplied is written into one here, and the worker quotes the one path
/// it does write the way `askpass::quoted` does.
pub const KEY_COMMAND_ENV: &str = "FIRETOWER_PI_KEY_COMMAND";

/// The API a custom endpoint is assumed to speak.
///
/// Every endpoint Phase 0 is for — Venice, a vLLM or llama.cpp server, an
/// OpenAI-compatible gateway — speaks this one. pi supports several more and a
/// connection cannot yet say which, so this is a default rather than a
/// decision: an endpoint speaking something else is a connection that does not
/// work, not one that works wrongly.
pub const CUSTOM_API: &str = "openai-completions";

/// What kind of connection this is, which is a reading of the row rather than
/// a column on it.
///
/// Derived from the provider and the base URL together: a provider pi already
/// knows is a key; the same provider somewhere else is a gateway; a provider
/// pi has never heard of is a custom endpoint, and needs a URL to be anything
/// at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// A plan somebody pays for. Not reachable in Phase 0 — pi's own OAuth
    /// sign-ins are Phase 1 — and here because the word is one of the four a
    /// connection row can say.
    Subscription,
    ApiKey,
    Gateway,
    CustomEndpoint,
}

impl Kind {
    /// How this reads on a connection row. From the approved prototype.
    pub fn label(&self) -> &'static str {
        match self {
            Kind::Subscription => "subscription",
            Kind::ApiKey => "API key",
            Kind::Gateway => "gateway",
            Kind::CustomEndpoint => "custom endpoint",
        }
    }

    /// Whether this kind can report what a turn cost.
    ///
    /// pi prices a turn from the table in its model configuration, and a custom
    /// endpoint has no table — we write zeroes, because a model entry must
    /// carry a cost. A zero is not a price, so an unpriced connection shows
    /// tokens and no money ever.
    pub fn priced(&self) -> bool {
        !matches!(self, Kind::CustomEndpoint)
    }

    /// Decide the kind from what a connection names.
    pub fn of(provider: &str, base_url: Option<&str>) -> Kind {
        match (known_provider(provider), base_url) {
            (true, None) => Kind::ApiKey,
            (true, Some(_)) => Kind::Gateway,
            (false, _) => Kind::CustomEndpoint,
        }
    }
}

/// A provider somebody can connect a key to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Provider {
    pub id: String,
    pub name: String,
    /// Where it answers. Known, so nobody is asked to supply it.
    pub base_url: String,
}

/// Everything a client needs to offer the list, in one call.
pub fn providers() -> Vec<Provider> {
    PROVIDERS
        .iter()
        .map(|known| Provider {
            id: known.id.to_string(),
            name: known.name.to_string(),
            base_url: known.base_url.to_string(),
        })
        .collect()
}

/// Where a provider Firetower ships with answers.
///
/// `None` for anything else, which is what makes it a custom endpoint.
pub fn provider_endpoint(id: &str) -> Option<&'static str> {
    known_by(id).map(|known| known.base_url)
}

/// One of [`PROVIDERS`] by its id.
fn known_by(id: &str) -> Option<&'static Known> {
    PROVIDERS.iter().find(|known| known.id == id)
}

/// One model a connection offers.
///
/// Only an id and a name, because that is all an OpenAI-compatible `/models`
/// answer is required to carry and all pi needs to offer it in a picker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Model {
    pub id: String,
    /// What to call it. The id again, when the endpoint gave no other name.
    pub name: String,
}

/// What this session authenticates to pi with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    /// pi's provider id — `openrouter`, `anthropic`, or one somebody named.
    pub provider: String,
    /// What the person calls this connection. Shown, never sent to a provider.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// What a custom endpoint said it serves, read from it when it was
    /// connected. Empty for a provider pi already knows, which brings its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<Model>,
}

impl Connection {
    pub fn kind(&self) -> Kind {
        Kind::of(&self.provider, self.base_url.as_deref())
    }

    /// Where to ask this connection what it serves.
    ///
    /// The base URL somebody typed, or the provider's own address when
    /// Firetower ships with it — see [`PROVIDERS`]. `None` only for a
    /// provider nobody named an address for, which `connection_fields`
    /// refuses before a row exists.
    pub fn endpoint(&self) -> Option<&str> {
        self.base_url
            .as_deref()
            .or_else(|| provider_endpoint(&self.provider))
    }

    /// The models this connection offers, as a picker's choices.
    ///
    /// **This is why a connection carries its models at all.** pi lists its
    /// own models, but only once it is running — and a session cannot start
    /// until somebody has picked one, so the picker cannot wait for the
    /// session. Which models a key may run is a property of the connection
    /// rather than of the harness, so the connection answers.
    ///
    /// The value is `<provider>/<id>`, which is how pi names a model and
    /// exactly what `ft_worker::pi::set_model` splits to build the command —
    /// the same id is offered by several providers at different prices, so the
    /// provider half is not decoration. Split on the **first** slash: an
    /// OpenRouter id carries its own vendor prefix, and `qwen/qwen4-35b-a3b`
    /// is one id rather than two.
    ///
    /// **This list can be ahead of what the session will take**, and that is
    /// not a bug in either list. It is the provider's catalogue as of the
    /// moment the key was connected; pi resolves a model against the
    /// catalogue *it* ships, which is pinned with the harness. Measured on one
    /// OpenRouter key against pi v1.8.0: 369 offered here, 2 of them pi cannot
    /// find. There is nothing to intersect against — pi's catalogue is a
    /// property of the binary and nothing reports it to the control plane — so
    /// the session is where that is caught: `set_model` is refused, the
    /// refusal is recorded against the session, and
    /// `PiNormaliser::models` is what the in-session picker offers instead.
    /// See `docs/pi.md`.
    pub fn model_choices(&self) -> Vec<crate::controls::Choice> {
        self.models
            .iter()
            .map(|model| crate::controls::Choice {
                label: model.name.clone(),
                value: format!("{}/{}", self.provider, model.id),
                note: None,
                // **Never.** These are the connection's own list, and
                // Firetower does not classify a list it did not write — see
                // `docs/adding-an-agent.md`.
                caution: None,
            })
            .collect()
    }

    /// What a session on this connection starts on, when nobody said.
    ///
    /// **Only when nothing else answered.** A model chosen on the New page
    /// wins, and so does the one this person last used — `carry_preferences`
    /// fills both before this is asked. The default exists for the case that
    /// produced the bug: nothing remembered, nothing chosen, and a session
    /// landing on whatever pi happened to pick.
    ///
    /// `None` for a custom endpoint, which is the honest answer — Firetower
    /// has never seen it and naming a model it may not serve would trade one
    /// surprise for a worse one. Those sessions start where they started
    /// before.
    ///
    /// In the picker's shape, `<provider>/<id>`, so what the picker shows and
    /// what the session runs are the same string.
    pub fn start_on(&self) -> Option<String> {
        known_by(&self.provider).map(|known| format!("{}/{}", known.id, known.start_on))
    }

    /// pi's `models.json`, naming this connection and nothing else.
    ///
    /// Three shapes, from one rule in pi's own reference: *a built-in provider
    /// id changes that provider; any other id adds one, and needs a `baseUrl`
    /// and an `api`.* So a key is one field against a provider pi already has,
    /// which keeps its catalogue and its prices; a gateway is that plus a URL;
    /// and a custom endpoint is a provider pi has never heard of, which has to
    /// carry its own models or offer none.
    ///
    /// Written by the worker, because two of the three things in it are only
    /// knowable there — see `ft_worker::pi`.
    pub fn models_json(&self) -> Value {
        let mut provider = Map::new();
        if !self.name.trim().is_empty() {
            provider.insert("name".into(), json!(self.name));
        }
        if let Some(base) = &self.base_url {
            provider.insert("baseUrl".into(), json!(base));
        }
        provider.insert("apiKey".into(), json!(format!("!${KEY_COMMAND_ENV}")));
        if self.kind() == Kind::CustomEndpoint {
            provider.insert("api".into(), json!(CUSTOM_API));
            provider.insert(
                "models".into(),
                Value::Array(self.models.iter().map(unpriced_model).collect()),
            );
        }
        json!({ "providers": { &self.provider: Value::Object(provider) } })
    }
}

/// One model of a custom endpoint, priced at nothing.
///
/// `cost` is required on a model entry, and nobody has priced this endpoint —
/// so the figures are zeroes and pi reports a cost of zero, which Firetower
/// already reads as *nothing was reported* rather than as free. See
/// `docs/pi.md`.
fn unpriced_model(model: &Model) -> Value {
    json!({
        "id": model.id,
        "name": model.name,
        "cost": { "input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0 },
    })
}

/// Whether pi ships with this provider, in which case it brings its own models
/// and their prices.
pub fn known_provider(id: &str) -> bool {
    provider_endpoint(id).is_some()
}

/// How a provider reads when one is named.
pub fn provider_label(id: &str) -> &str {
    known_by(id).map_or(id, |known| known.name)
}

/// The providers a connection can be made to without naming a URL.
///
/// **Short on purpose, and the rule that decides the length is not taste:
/// Firetower offers a provider when it can ask that provider what it
/// serves.** A pi session needs a model before it can start, pi reports its
/// own models only once it is running, and nothing here keeps a catalogue —
/// so the list comes from the provider's own `/models`, read with the key,
/// at the moment the connection is made. A provider whose `/models` does not
/// answer a bearer token is one we would list a name for and then be unable
/// to start a session on, which is worse than not offering it.
///
/// That leaves out two obvious names. **Anthropic** wants `x-api-key` and an
/// `anthropic-version` header; **Google Gemini** wants its key in the query
/// or in `x-goog-api-key`. Both are first-class in pi and neither is here,
/// because reading their catalogues is a different request than the one this
/// makes. They are the first candidates when that is worth building.
///
/// **A base URL is not a catalogue.** An earlier round of this kept no table
/// at all, on the reasoning that a provider list goes stale the way
/// `claude_models()` does. That conflated two things: a provider's *address*
/// does not churn, and its *model list* does. This is the table of addresses,
/// and it exists precisely so the list that does churn is never written down
/// — it is fetched from the address.
///
/// `start_on` is the one exception, and it is a deliberate one: **one model,
/// not a list.** A single name rots slowly and costs one line to change; a
/// curated set of "popular models" is `claude_models()` again, the file this
/// documentation already calls the list that goes stale by itself. What it
/// buys is that a session nobody has chosen for starts somewhere a person
/// would have chosen, rather than on whatever pi picks — which is how a
/// session ran `moonshotai/kimi-k2.7-code` without anybody asking for it.
pub const PROVIDERS: &[Known] = &[
    Known {
        id: "openrouter",
        name: "OpenRouter",
        base_url: "https://openrouter.ai/api/v1",
        // The alias, not a pinned build: it follows the family the way
        // `opus[1m]` does for Claude Code, so this line does not need
        // changing the week a point release lands.
        start_on: "~anthropic/claude-sonnet-latest",
    },
    Known {
        id: "openai",
        name: "OpenAI",
        base_url: "https://api.openai.com/v1",
        start_on: "gpt-5.3-codex",
    },
    Known {
        id: "deepseek",
        name: "DeepSeek",
        base_url: "https://api.deepseek.com",
        start_on: "deepseek-v4-pro",
    },
    Known {
        id: "groq",
        name: "Groq",
        base_url: "https://api.groq.com/openai/v1",
        start_on: "openai/gpt-oss-120b",
    },
    Known {
        id: "xai",
        name: "xAI",
        base_url: "https://api.x.ai/v1",
        start_on: "grok-4.7",
    },
    Known {
        id: "mistral",
        name: "Mistral",
        base_url: "https://api.mistral.ai/v1",
        start_on: "mistral-large-latest",
    },
];

/// A provider Firetower ships with.
///
/// **`start_on` is checked against pi's own catalogue, not the provider's.**
/// A model the provider serves but pi has never heard of cannot be switched
/// to — that is the whole of the bug this feature was reopened for — so each
/// of these was read out of `get_available_models` for that provider against
/// the pinned v1.8.0 binary. Coding-tuned where the provider has one, and the
/// capable rather than the cheap one, because this is what runs when nobody
/// said otherwise.
pub struct Known {
    pub id: &'static str,
    pub name: &'static str,
    pub base_url: &'static str,
    /// What a session on this provider starts on when nothing is remembered
    /// and nothing was chosen. Named as the provider names it, without the
    /// provider half — [`Connection::start_on`] adds that.
    pub start_on: &'static str,
}

/// What a connection row says about itself.
///
/// **Verbatim from the approved prototype.** Both halves are here so the two
/// clients cannot drift from each other or from the server, and so a review can
/// read every string a person sees in one place.
pub mod copy {
    use super::{Connection, Kind};

    /// The line under a connection's name.
    ///
    /// A custom endpoint reports no pricing, so it says so and shows tokens
    /// without a cost — never a zero.
    pub fn connection_note(connection: &Connection) -> String {
        match connection.kind().priced() {
            false => UNPRICED_ROW.to_string(),
            true => models_on_a_key(connection.models.len()),
        }
    }

    /// `<n> models on a key`, for a connection that reported a count.
    pub fn models_on_a_key(n: usize) -> String {
        format!("{n} models on a key")
    }

    pub const UNPRICED_ROW: &str = "unpriced — tokens only";

    /// `<connection> · unpriced, tokens only`, on the turn line.
    pub fn unpriced_turn(connection: &str) -> String {
        format!("{connection} · unpriced, tokens only")
    }

    /// `<connection> · <price>`, on the turn line.
    pub fn priced_turn(connection: &str, price: &str) -> String {
        format!("{connection} · {price}")
    }

    /// `No provider matched “<term>”. Add it by URL.`
    pub fn no_provider_matched(term: &str) -> String {
        format!("No provider matched “{term}”. Add it by URL.")
    }

    pub const ADD_A_CONNECTION: &str = "Add a connection";
    pub const USE_A_CUSTOM_ENDPOINT: &str = "Use a custom endpoint";
    pub const BASE_URL: &str = "Base URL";
    pub const SERVED_BY: &str = "Served by";
    pub const ONLY_HARNESS_WITH_A_BASE_URL: &str = "the only harness that takes a base URL";

    /// The four words a connection's kind can be.
    pub fn kind_label(kind: Kind) -> &'static str {
        kind.label()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key_connection() -> Connection {
        Connection {
            provider: "openrouter".into(),
            name: "Personal OpenRouter".into(),
            base_url: None,
            models: Vec::new(),
        }
    }

    #[test]
    fn a_key_against_a_provider_pi_knows_changes_only_its_key() {
        let file = key_connection().models_json();
        let provider = &file["providers"]["openrouter"];
        assert_eq!(provider["apiKey"], "!$FIRETOWER_PI_KEY_COMMAND");
        // **No `models` and no `api`.** pi's rule is that registering only a
        // key or a URL against a provider it ships keeps that provider's
        // catalogue and prices; listing models would replace them.
        assert!(provider.get("models").is_none());
        assert!(provider.get("api").is_none());
        assert!(provider.get("baseUrl").is_none());
        assert_eq!(key_connection().kind(), Kind::ApiKey);
    }

    #[test]
    fn a_base_url_on_a_provider_pi_knows_is_a_gateway() {
        let connection = Connection {
            base_url: Some("https://us.openrouter.ai/api/v1".into()),
            ..key_connection()
        };
        assert_eq!(connection.kind(), Kind::Gateway);
        assert!(connection.kind().priced());
        let file = connection.models_json();
        assert_eq!(
            file["providers"]["openrouter"]["baseUrl"],
            "https://us.openrouter.ai/api/v1"
        );
        // Still pi's own catalogue: a gateway in front of a provider serves
        // that provider's models at that provider's prices.
        assert!(file["providers"]["openrouter"].get("models").is_none());
    }

    #[test]
    fn a_provider_pi_has_never_heard_of_carries_its_own_models_at_no_price() {
        let connection = Connection {
            provider: "venice".into(),
            name: "Venice".into(),
            base_url: Some("https://api.venice.ai/api/v1".into()),
            models: vec![
                Model {
                    id: "venice-uncensored".into(),
                    name: "venice-uncensored".into(),
                },
                Model {
                    id: "qwen3-4b".into(),
                    name: "Qwen3 4B".into(),
                },
            ],
        };
        assert_eq!(connection.kind(), Kind::CustomEndpoint);
        assert!(!connection.kind().priced());
        let provider = connection.models_json()["providers"]["venice"].clone();
        assert_eq!(provider["api"], CUSTOM_API);
        assert_eq!(provider["baseUrl"], "https://api.venice.ai/api/v1");
        let models = provider["models"].as_array().unwrap().clone();
        assert_eq!(models.len(), 2);
        // Zeroes, because a model entry must carry a cost and nobody has
        // priced this one. Read back as nothing reported, never as free.
        assert_eq!(models[0]["cost"]["input"], 0);
        assert_eq!(models[0]["cost"]["output"], 0);
        assert_eq!(models[1]["name"], "Qwen3 4B");
    }

    /// An endpoint that answered with nothing is a connection with no models,
    /// and that is the finding. Nothing is invented to fill the list.
    #[test]
    fn an_endpoint_that_offered_nothing_offers_nothing() {
        let connection = Connection {
            provider: "venice".into(),
            name: "Venice".into(),
            base_url: Some("https://api.venice.ai/api/v1".into()),
            models: Vec::new(),
        };
        let provider = connection.models_json()["providers"]["venice"].clone();
        assert_eq!(provider["models"], json!([]));
        assert_eq!(copy::connection_note(&connection), "unpriced — tokens only");
    }

    /// It still round-trips as JSON, which is how it reaches a client — the
    /// *worker* is sent the file rather than this.
    #[test]
    fn it_survives_being_written_down_and_read_back() {
        let connection = Connection {
            provider: "venice".into(),
            name: "Venice".into(),
            base_url: Some("https://api.venice.ai/api/v1".into()),
            models: vec![Model {
                id: "m".into(),
                name: "m".into(),
            }],
        };
        let text = serde_json::to_string(&connection).unwrap();
        assert_eq!(
            serde_json::from_str::<Connection>(&text).unwrap(),
            connection
        );
    }

    /// The picker's choices, in the spelling pi takes back.
    #[test]
    fn a_connection_offers_its_models_as_the_picker_wants_them() {
        let connection = Connection {
            provider: "openrouter".into(),
            name: "Personal OpenRouter".into(),
            base_url: None,
            models: vec![Model {
                id: "deepseek/deepseek-v4.1-flash-1017".into(),
                name: "DeepSeek V4.1 Flash".into(),
            }],
        };
        let choices = connection.model_choices();
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0].label, "DeepSeek V4.1 Flash");
        // `<provider>/<id>`, which `ft_worker::pi::apply` splits on the first
        // slash to build `set_model`. A model id may itself hold slashes.
        assert_eq!(
            choices[0].value,
            "openrouter/deepseek/deepseek-v4.1-flash-1017"
        );
        assert_eq!(choices[0].caution, None);
        // A connection nobody has asked yet offers nothing, rather than a
        // catalogue somebody wrote down.
        assert!(Connection {
            models: Vec::new(),
            ..connection
        }
        .model_choices()
        .is_empty());
    }

    /// A provider Firetower ships with knows where it lives; one it does not
    /// is nothing without an address.
    #[test]
    fn a_connection_knows_where_to_ask() {
        let known = Connection {
            provider: "openrouter".into(),
            name: "k".into(),
            base_url: None,
            models: Vec::new(),
        };
        assert_eq!(known.endpoint(), Some("https://openrouter.ai/api/v1"));
        // What somebody typed wins: that is what a gateway is.
        assert_eq!(
            Connection {
                base_url: Some("https://us.openrouter.ai/api/v1".into()),
                ..known.clone()
            }
            .endpoint(),
            Some("https://us.openrouter.ai/api/v1")
        );
        assert_eq!(
            Connection {
                provider: "venice".into(),
                ..known.clone()
            }
            .endpoint(),
            None
        );
        // Every provider offered has an address, because being able to ask it
        // what it serves is the condition for offering it at all.
        for p in providers() {
            assert!(
                p.base_url.starts_with("https://"),
                "{} has no address",
                p.id
            );
            assert_eq!(provider_endpoint(&p.id), Some(p.base_url.as_str()));
        }
    }

    /// **A provider pi ships with does not carry its models anywhere.**
    ///
    /// This is the whole of the fix for a session that would not start: one
    /// OpenRouter key lists 424 models, pi discovers them itself, and the file
    /// that names them would be 28.5 kB of nothing useful. Only a provider pi
    /// has never heard of has to be told, because for those it reports none.
    #[test]
    fn a_known_provider_tells_pi_nothing_it_can_find_out() {
        let many: Vec<Model> = (0..424)
            .map(|n| Model {
                id: format!("vendor/some-fairly-long-model-name-{n}"),
                name: format!("Vendor: Some Fairly Long Model Name {n}"),
            })
            .collect();

        let known = Connection {
            provider: "openrouter".into(),
            name: "Personal OpenRouter".into(),
            base_url: None,
            models: many.clone(),
        };
        let file = serde_json::to_string(&known.models_json()).unwrap();
        assert!(
            file.len() < 256,
            "a provider pi knows wrote {} bytes of models it can list itself",
            file.len()
        );

        // And the one that does have to be told still is, in full.
        let custom = Connection {
            provider: "venice".into(),
            base_url: Some("https://api.venice.ai/api/v1".into()),
            ..known
        };
        let listed = custom.models_json()["providers"]["venice"]["models"]
            .as_array()
            .map(|m| m.len());
        assert_eq!(listed, Some(424));
    }

    #[test]
    fn the_rows_say_what_the_prototype_says() {
        assert_eq!(
            copy::connection_note(&key_connection()),
            "0 models on a key"
        );
        assert_eq!(copy::models_on_a_key(312), "312 models on a key");
        assert_eq!(
            copy::unpriced_turn("Venice"),
            "Venice · unpriced, tokens only"
        );
        assert_eq!(copy::priced_turn("Work key", "$0.004"), "Work key · $0.004");
        assert_eq!(
            copy::no_provider_matched("venice"),
            "No provider matched “venice”. Add it by URL."
        );
        assert_eq!(Kind::Subscription.label(), "subscription");
        assert_eq!(Kind::ApiKey.label(), "API key");
        assert_eq!(Kind::Gateway.label(), "gateway");
        assert_eq!(Kind::CustomEndpoint.label(), "custom endpoint");
    }

    /// Every provider names a model, in the shape the picker uses.
    ///
    /// **The shape is the half a test can check.** That each one is in pi's
    /// own catalogue was checked against the v1.8.0 binary — the list a
    /// `set_model` resolves against — and nothing here can re-check it
    /// without running pi. What this does catch is the other way it breaks:
    /// a provider added to the table with no default, or one written with
    /// the provider half already on the front, which would reach pi as
    /// `openrouter/openrouter/…`.
    #[test]
    fn every_provider_starts_a_session_somewhere() {
        for known in PROVIDERS {
            assert!(
                !known.start_on.is_empty(),
                "{} names no model to start on",
                known.id
            );
            assert!(
                !known.start_on.starts_with(&format!("{}/", known.id)),
                "{}'s default already carries its provider: {}",
                known.id,
                known.start_on
            );
            let connection = Connection {
                provider: known.id.to_string(),
                name: "A key".into(),
                base_url: None,
                models: Vec::new(),
            };
            assert_eq!(
                connection.start_on().as_deref(),
                Some(format!("{}/{}", known.id, known.start_on).as_str())
            );
        }
    }

    /// A gateway keeps its provider's default; an endpoint nobody shipped has
    /// none.
    ///
    /// Naming a model for an endpoint Firetower has never seen would be
    /// guessing at somebody else's catalogue — and a start that fails because
    /// of our guess is worse than the one it replaced.
    #[test]
    fn only_a_provider_firetower_ships_with_names_a_default() {
        let gateway = Connection {
            provider: "openrouter".into(),
            name: "Through a gateway".into(),
            base_url: Some("https://eu.openrouter.ai/api/v1".into()),
            models: Vec::new(),
        };
        assert_eq!(gateway.kind(), Kind::Gateway);
        assert!(gateway.start_on().is_some());

        let custom = Connection {
            provider: "venice".into(),
            name: "Venice".into(),
            base_url: Some("https://api.venice.ai/api/v1".into()),
            models: Vec::new(),
        };
        assert_eq!(custom.kind(), Kind::CustomEndpoint);
        assert_eq!(custom.start_on(), None);
    }
}
