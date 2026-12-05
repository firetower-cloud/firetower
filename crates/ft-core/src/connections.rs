//! What a pi session is connected to, and the file that tells pi about it.
//!
//! Every other harness authenticates as one account against one provider. pi
//! does not: its models span providers, so a connection names *which* provider
//! a key is for, and optionally a base URL to reach it at. Three shapes come
//! out of that pair, and [`Kind`] is the whole of it.
//!
//! The value travels from the control plane to the worker in the session's
//! environment, under [`CONNECTION_ENV`] — the same channel
//! [`crate::PREFERRED_ENV`] uses, and for the same reason: the worker already
//! inherits the session's environment, so there is no launch frame to version
//! and no fleet to upgrade in step.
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

/// The variable the session's connection travels in, as JSON of [`Connection`].
pub const CONNECTION_ENV: &str = "FIRETOWER_AGENT_CONNECTION";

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
pub struct Provider {
    pub id: String,
    pub name: String,
}

/// Everything a client needs to offer the list, in one call.
pub fn providers() -> Vec<Provider> {
    PROVIDERS
        .iter()
        .map(|(id, name)| Provider {
            id: (*id).to_string(),
            name: (*name).to_string(),
        })
        .collect()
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

    /// Read the connection the control plane put in this session's environment.
    ///
    /// Absent or unreadable means no connection, which is the ordinary state
    /// for every harness but this one and for a pi session on a host-local key.
    pub fn from_env() -> Option<Connection> {
        let raw = std::env::var(CONNECTION_ENV).ok()?;
        serde_json::from_str(&raw).ok()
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
    PROVIDERS.iter().any(|(known, _)| *known == id)
}

/// How a provider reads when one is named.
pub fn provider_label(id: &str) -> &str {
    PROVIDERS
        .iter()
        .find(|(known, _)| *known == id)
        .map(|(_, label)| *label)
        .unwrap_or(id)
}

/// The providers pi v1.8.0 authenticates with a single API-key variable.
///
/// **pi's list, not ours.** Taken from its `providers.md` at the pinned tag,
/// and it is the set a person picks from when connecting a key. It is not a
/// model catalogue — what models a provider offers is pi's answer, asked per
/// session — so it goes stale only when pi adds a provider, which is a version
/// bump away rather than a release away.
///
/// GitHub Copilot is deliberately absent: its terms do not cover this.
pub const PROVIDERS: &[(&str, &str)] = &[
    ("anthropic", "Anthropic"),
    ("ant-ling", "Ant Ling"),
    ("openai", "OpenAI"),
    ("deepseek", "DeepSeek"),
    ("nvidia", "NVIDIA NIM"),
    ("google", "Google Gemini"),
    ("mistral", "Mistral"),
    ("groq", "Groq"),
    ("cerebras", "Cerebras"),
    ("xai", "xAI"),
    ("openrouter", "OpenRouter"),
    ("vercel", "Vercel AI Gateway"),
    ("zai", "ZAI Coding Plan"),
    ("opencode", "OpenCode Zen and Go"),
    ("radius", "Radius"),
    ("huggingface", "Hugging Face"),
    ("fireworks", "Fireworks"),
    ("together", "Together AI"),
    ("baseten", "Baseten"),
    ("kimi", "Kimi For Coding"),
    ("meta", "Meta"),
    ("minimax", "MiniMax"),
    ("moonshot", "Moonshot AI"),
    ("xiaomi", "Xiaomi MiMo"),
    ("azure", "Azure OpenAI"),
    ("bedrock", "Amazon Bedrock"),
    ("vertex", "Google Vertex AI"),
    ("cloudflare", "Cloudflare AI Gateway"),
];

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

    #[test]
    fn it_survives_the_environment_it_travels_in() {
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
}
