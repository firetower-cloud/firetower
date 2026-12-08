//! Asking a custom endpoint what it serves.
//!
//! pi prices and lists the providers it ships with. A provider it has never
//! heard of brings nothing: verified against v1.8.0, a custom provider with no
//! `models` in `models.json` reports **zero** models to
//! `get_available_models`, so "connect Venice by URL and see its models
//! listed" cannot come from the harness. Somebody has to read the endpoint's
//! own `/models`, and this is that somebody.
//!
//! **This is an outbound request to a URL a person typed, from the control
//! plane, carrying their key.** That is server-side request forgery, and the
//! policy below is the security review's rather than a reading of what seems
//! reasonable:
//!
//! * **HTTPS only, on port 443.** No other scheme and no other port, so there
//!   is no plaintext leg and nothing aimed at a service that happens to be
//!   listening somewhere odd.
//! * **No credentials in the URL** — no userinfo, and no query string at all,
//!   because a key in a query parameter is a key in every log between here and
//!   there.
//! * **No IPv6 zone identifiers, and no authority syntax that two parsers
//!   could read differently.**
//! * **Every IANA special-purpose range is refused**, v4 and v6, including the
//!   metadata addresses — `169.254.169.254` and Azure's `168.63.129.16` — and
//!   the names that resolve to them.
//! * **And the names that can only mean the local machine**, `localhost`
//!   among them, refused at the point the URL is submitted rather than at the
//!   fetch that follows it. An address typed as digits was judged there
//!   already; a name was not, so `https://localhost/v1` was stored as a
//!   working connection and failed later with nothing on screen.
//! * **Every address the host resolves to is checked, and the request is then
//!   pinned to one that passed.** Validating DNS and letting the client
//!   resolve again is a rebinding hole; `reqwest`'s `resolve` overrides the
//!   lookup without touching the hostname, so certificate verification and SNI
//!   still check the name that was typed.
//! * **No redirects.** A redirect is the far end choosing the next address.
//! * **No ambient proxy**, a ten-second deadline, and a cap on what is read.
//!
//! Re-checked on every refresh, not only the first connect: a name that was
//! fine in March is not evidence about the same name in June.
//!
//! One documented exception, off unless it is set: [`LOOPBACK_ALLOWED`] lets
//! this reach `127.0.0.0/8` and `::1` over plain HTTP, so a local stub can
//! stand in for an endpoint nobody has a key for. It widens nothing else —
//! private ranges, link-local and the metadata addresses are refused with it
//! set exactly as they are without.
//!
//! **Where this request is made from is still the open question.** A worker is
//! the machine that has to reach the endpoint at turn time, and is often the
//! only one that can — a self-hosted endpoint on a private network is refused
//! here and works perfectly well there. It is not automatically safer, though:
//! a worker inside a customer's network can be the better pivot. The answer is
//! a worker *the caller is already authorised to run code on*, with this same
//! policy enforced wherever it runs, and it needs a worker message — which is
//! a `PROTOCOL_VERSION` bump this ticket is fenced out of. See `docs/pi.md`.

use ft_core::connections::Model;
use std::net::IpAddr;
use std::time::Duration;

/// Lets this reach a loopback address, for a stub standing in for a provider.
///
/// Off unless it is set. It does not widen anything else: a private or
/// link-local address is refused with it set exactly as it is without.
pub const LOOPBACK_ALLOWED: &str = "FIRETOWER_ALLOW_LOOPBACK_ENDPOINTS";

/// How long the far end has to answer before this gives up.
const PATIENCE: Duration = Duration::from_secs(10);

/// How much of an answer is read before it is abandoned.
///
/// OpenRouter's catalogue is a few hundred kilobytes; a megabyte is room for
/// several times that and still a bound on something a stranger controls.
const MOST: usize = 1024 * 1024;

/// Why an endpoint could not be asked, or would not say.
#[derive(Debug)]
pub enum Refused {
    /// The URL itself is not one this will fetch.
    Url(String),
    /// The endpoint answered, and said no.
    Credential(String),
    /// Nothing usable came back.
    Unreachable(String),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::Url(why) | Refused::Credential(why) | Refused::Unreachable(why) => {
                f.write_str(why)
            }
        }
    }
}

/// Ask `base_url` what models it serves, authenticating with `key`.
///
/// An empty list is an answer and not a failure: an endpoint that offers
/// nothing is a connection with no models, which is the finding rather than
/// something to paper over.
pub async fn models(base_url: &str, key: &str) -> Result<Vec<Model>, Refused> {
    // **The narrower question first, because it is the one pi asks.** From
    // pi's `providers.md`: with a key it lists only the models *that key may
    // use*, from `/models/user`, reflecting the guardrails and provider
    // restrictions set on it. Plain `/models` is the catalogue, so asking it
    // offers models the key may be refused for at request time — a failure
    // nobody could diagnose from the picker that offered it.
    //
    // The fallback is pi's own, from the same paragraph: a base URL that does
    // not have the endpoint — a proxy standing in for OpenRouter — makes pi
    // list everything, and it makes this do the same.
    //
    // **One deliberate difference.** A key that is *rejected* at
    // `/models/user` does not fall back here, where pi would. OpenRouter's
    // plain `/models` answers without a key at all, so falling back would
    // store a connection whose key is already known to be refused and let it
    // fail on the first turn instead. Checking the key while somebody is
    // looking at the form is worth more than matching pi exactly.
    match ask(base_url, "models/user", key).await {
        Ok(models) if !models.is_empty() => return Ok(models),
        Err(refused @ Refused::Credential(_)) => return Err(refused),
        Ok(_) | Err(_) => {}
    }
    ask(base_url, "models", key).await
}

/// One question to one endpoint.
async fn ask(base_url: &str, path: &str, key: &str) -> Result<Vec<Model>, Refused> {
    let url = reqwest::Url::parse(&format!("{}/{path}", base_url.trim_end_matches('/')))
        .map_err(|e| Refused::Url(format!("that is not a URL Firetower can read: {e}")))?;
    let (host, port, pinned) = checked(&url).await?;

    let client = reqwest::Client::builder()
        .timeout(PATIENCE)
        // A redirect is the far end picking the next address. Everything
        // above checked the address the person named, and only that one.
        .redirect(reqwest::redirect::Policy::none())
        // An ambient proxy is another machine choosing the destination, and
        // it would also be handed the key.
        .no_proxy()
        // The lookup is overridden, the hostname is not — so certificate
        // verification and SNI still check the name that was typed, and the
        // name cannot answer differently on the second lookup because there
        // is no second lookup.
        .resolve(&host, std::net::SocketAddr::new(pinned, port))
        .build()
        .map_err(|e| Refused::Unreachable(e.to_string()))?;

    let answer = client
        .get(url)
        .bearer_auth(key)
        .send()
        .await
        .map_err(|e| Refused::Unreachable(format!("that endpoint did not answer: {e}")))?;

    let status = answer.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(Refused::Credential(
            "that endpoint refused the key. Check the key and the base URL.".into(),
        ));
    }
    if !status.is_success() {
        return Err(Refused::Unreachable(format!(
            "that endpoint answered {} when asked what models it serves",
            status.as_u16()
        )));
    }

    let body = within_bounds(answer).await?;
    let parsed: serde_json::Value = serde_json::from_slice(&body)
        .map_err(|_| Refused::Unreachable("that endpoint did not answer with JSON".into()))?;
    Ok(read(&parsed))
}

/// Read an answer, giving up the moment it is longer than [`MOST`].
///
/// **The bound is applied while reading, not after.** This used to call
/// `bytes()` — which buffers the whole body — and check the length
/// afterwards, so the check was reached only if the far end chose to stop.
/// Against an endpoint that does not, the check is never reached at all:
/// measured here, a chunked answer with no declared length ran until the test
/// harness gave up at ten seconds, by which point it had been handed hundreds
/// of megabytes.
///
/// That matters more than the usual size-limit argument because **the control
/// plane is shared by every session on the installation**. The URL is one
/// person's connection setting, typed into a form or arrived at by being
/// talked into it; spending the host's memory from there reaches everybody
/// else on it.
///
/// A declared `Content-Length` over the limit is refused without reading a
/// byte. A body that declares nothing, or declares a lie, is caught chunk by
/// chunk — so what is ever held is [`MOST`] plus the one chunk in hand, and
/// the declared length is never used to size an allocation.
async fn within_bounds(mut answer: reqwest::Response) -> Result<Vec<u8>, Refused> {
    let too_much =
        || Refused::Unreachable("that endpoint sent more than Firetower will read".into());
    if answer
        .content_length()
        .is_some_and(|size| size > MOST as u64)
    {
        return Err(too_much());
    }
    let mut body: Vec<u8> = Vec::new();
    while let Some(chunk) = answer
        .chunk()
        .await
        .map_err(|e| Refused::Unreachable(format!("that endpoint stopped mid-answer: {e}")))?
    {
        if body.len() + chunk.len() > MOST {
            return Err(too_much());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// The models in an OpenAI-shaped `/models` answer, less the ones that
/// cannot do this job.
///
/// `{"data":[{"id":…}]}` is the shape OpenAI defined and every compatible
/// endpoint copies, including Venice's. A bare array is accepted too, because
/// several self-hosted servers answer with one and refusing would be pedantry
/// about a list we can plainly read.
///
/// **A model that cannot call tools cannot be a coding agent.** It cannot read
/// a file or run a command, so offering one is offering something that will
/// disappoint on the first turn — 55 of OpenRouter's 424 are in that state,
/// including image and audio models. OpenRouter says which in
/// `supported_parameters`, and this respects that.
///
/// Two rules keep it from becoming a judgement of our own:
///
/// * **An absent field is not a "no".** A custom endpoint, or any plain
///   OpenAI-shaped `/models`, says nothing about parameters — so everything it
///   listed is offered. We do not classify a list we did not write; we respect
///   a classification the provider wrote.
/// * **A filter that empties the list is worse than no filter.** If respecting
///   the field would leave nothing, the unfiltered list is offered instead: a
///   connection with no models cannot start a session, and that is a worse
///   answer than one with models somebody can judge for themselves.
///
/// Deliberately **not** a list of model names. Names churn and a list of bad
/// ones goes stale by itself — the same trap `claude_models()` is.
pub fn read(answer: &serde_json::Value) -> Vec<Model> {
    let list = answer
        .get("data")
        .and_then(|d| d.as_array())
        .or_else(|| answer.as_array());
    let Some(list) = list else {
        return Vec::new();
    };
    let named: Vec<(Model, Option<bool>)> = list
        .iter()
        .filter_map(|m| {
            let id = m.get("id").and_then(|i| i.as_str())?.trim();
            if id.is_empty() {
                return None;
            }
            let name = m
                .get("name")
                .and_then(|n| n.as_str())
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .unwrap_or(id);
            // `None` where the provider said nothing about parameters, which
            // is not the same as saying no.
            let tools = m
                .get("supported_parameters")
                .and_then(|p| p.as_array())
                .map(|p| p.iter().any(|v| v.as_str() == Some("tools")));
            Some((
                Model {
                    id: id.to_string(),
                    name: name.to_string(),
                },
                tools,
            ))
        })
        .collect();

    let usable: Vec<Model> = named
        .iter()
        .filter(|(_, tools)| tools.unwrap_or(true))
        .map(|(model, _)| model.clone())
        .collect();

    let offered = match usable.is_empty() {
        // Every model it listed says it cannot call a tool, which is more
        // likely a provider describing itself in a shape we misread than a
        // provider with nothing to offer. Offer what it said.
        true => named.into_iter().map(|(model, _)| model).collect(),
        false => usable,
    };
    one_row_per_model(offered)
}

/// One row per model, where the provider lists the same one several times.
///
/// OpenRouter sells a model under its id and again under `<id>:<tag>` —
/// `:batch`, `:free`, `:tee` on one key — so `DeepSeek V4.1 Flash 1017`,
/// `(batch)` and `(TEE)` are three rows for one model. Measured on a real
/// key: 369 offered, 296 distinct, **73 rows that are a second listing of
/// something already there**.
///
/// **There is no table of suffixes here, and that is the point.** A row is a
/// duplicate when the id before its first colon is itself on the list. That
/// needs no opinion about what `batch` means, folds in whatever tag the
/// provider invents next, and — the part that matters — **cannot drop a
/// model**, because it only ever removes a row whose base is still present.
///
/// The five that would have gone under a naive collapse are exactly why it
/// is written this way: `baidu/ernie-5.5-flash-preview:free` and four others
/// exist *only* as a suffixed variant, with no plain form to fold into, and
/// they are kept.
///
/// **What this does cost**, said plainly: the tiers go. `:batch` is about
/// half price and answers on its own schedule, `:tee` runs in an enclave and
/// costs more, `:free` is nothing and is rate-limited. A person who wanted a
/// specific tier of a model now gets the model. Keeping one of them would
/// mean deciding which tier is a real choice and which is noise — the price
/// is different in all three cases, so the data does not decide it, and a
/// judgement about what `batch` means is the editorial curation this is the
/// alternative to. If tiers are worth offering they are a second control on a
/// row, not extra rows in a list of models.
fn one_row_per_model(models: Vec<Model>) -> Vec<Model> {
    let ids: std::collections::HashSet<&str> = models.iter().map(|m| m.id.as_str()).collect();
    let duplicate: Vec<bool> = models
        .iter()
        .map(|m| {
            m.id.split_once(':')
                .is_some_and(|(base, _)| ids.contains(base))
        })
        .collect();
    models
        .into_iter()
        .zip(duplicate)
        .filter_map(|(model, duplicate)| (!duplicate).then_some(model))
        .collect()
}

/// Whether a base URL is one somebody could have meant, said before anything
/// is fetched.
///
/// Shape, and as much of the destination as can be judged without a lookup:
/// an address somebody typed as digits is one we can rule on here, and a name
/// a cloud answers for itself needs no resolving either. **Both are refused
/// at the point the connection is made**, so that an endpoint Firetower will
/// never fetch from is never stored as though it might work. What needs DNS is
/// decided at fetch time by [`out_of_bounds`], which is also where a name that
/// resolves somewhere prohibited is caught.
pub fn check_url(base: &str) -> Result<(), String> {
    let relaxed = std::env::var_os(LOOPBACK_ALLOWED).is_some();
    let url = reqwest::Url::parse(base.trim())
        .map_err(|e| format!("that is not a URL Firetower can read: {e}"))?;
    match url.scheme() {
        "https" => {}
        "http" if relaxed => {}
        other => return Err(format!("a base URL has to be https, not {other}")),
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err("that URL names no host".into());
    }
    if url.host_str().is_some_and(|h| h.contains('%')) {
        return Err("that URL names a zone, not a host".into());
    }
    if let Some(host) = url.host_str() {
        if metadata_name(host) {
            return Err(cannot_reach(host));
        }
        // A name that can only mean this machine. Judged here and not left to
        // the lookup, because the lookup happens after the row is written.
        if local_name(host) && !relaxed {
            return Err(cannot_reach(host));
        }
        // An address typed as digits needs no lookup to judge, and judging it
        // now is the difference between refusing a connection and storing one
        // that will never fetch.
        if let Ok(address) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
            if out_of_bounds(address, relaxed).is_some() {
                return Err(cannot_reach(host));
            }
        }
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("put the key in the key field, not in the URL".into());
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err("a base URL is an address, with nothing after it".into());
    }
    if url.port().is_some_and(|p| p != 443) && !relaxed {
        return Err("a base URL has to be on port 443".into());
    }
    Ok(())
}

/// The host, the port, and the one address this is allowed to connect to.
async fn checked(url: &reqwest::Url) -> Result<(String, u16, IpAddr), Refused> {
    let relaxed = std::env::var_os(LOOPBACK_ALLOWED).is_some();
    match url.scheme() {
        "https" => {}
        "http" if relaxed => {}
        other => {
            return Err(Refused::Url(format!(
                "a base URL has to be https, not {other}"
            )))
        }
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Refused::Url(
            "put the key in the key field, not in the URL".into(),
        ));
    }
    if url.query().is_some() {
        return Err(Refused::Url(
            "a base URL cannot carry a query string".into(),
        ));
    }
    let host = url
        .host_str()
        .ok_or_else(|| Refused::Url("that URL names no host".into()))?
        .to_string();
    // A zone identifier is a route off this machine's own interfaces and
    // means nothing to anybody else.
    if host.contains('%') {
        return Err(Refused::Url("that URL names a zone, not a host".into()));
    }
    if metadata_name(&host) || (local_name(&host) && !relaxed) {
        return Err(Refused::Url(cannot_reach(&host)));
    }
    let port = url
        .port_or_known_default()
        .ok_or_else(|| Refused::Url("that URL names no port".into()))?;
    if port != 443 && !relaxed {
        return Err(Refused::Url(format!(
            "a base URL has to be on port 443, not {port}"
        )));
    }

    let addresses: Vec<IpAddr> = tokio::net::lookup_host((host.as_str(), port))
        .await
        .map_err(|e| Refused::Unreachable(format!("{host} could not be looked up: {e}")))?
        .map(|socket| socket.ip())
        .collect();
    if addresses.is_empty() {
        return Err(Refused::Unreachable(format!(
            "{host} could not be looked up"
        )));
    }
    // Every one of them, not the first: a name that answers with one address
    // Firetower will reach and one it will not is a name it will not reach.
    for address in &addresses {
        if out_of_bounds(*address, relaxed).is_some() {
            return Err(Refused::Url(cannot_reach(&host)));
        }
    }
    Ok((host, port, addresses[0]))
}

/// What somebody sees when the address they typed is one this will not fetch.
///
/// **The non-obvious fact is where the request is made from.** Nothing on the
/// form says the control plane makes it, so "that is a private address" reads
/// as a rule rather than a reason — and the obvious next move, checking the
/// address from the machine they are sitting at, confirms the wrong thing.
///
/// The internal reason (`a private address`, `a metadata service`) is kept
/// out of it deliberately: it does not change what to type instead, and
/// naming the range a refusal came from tells somebody probing exactly which
/// ones are interesting.
fn cannot_reach(host: &str) -> String {
    format!(
        "Firetower cannot reach {host}. It connects from its own server, \
         so use an address reachable from the internet."
    )
}

/// The names that can only mean the machine they were typed on.
///
/// **This is the gap that let `https://localhost/v1` be stored as a working
/// connection.** The address rules below judge a host typed as digits, and
/// `localhost` is the same address typed as a word — so it passed, the row
/// was written saying `connected`, and the fetch that would have refused it
/// happened afterwards where nobody saw it. `a_base_url_has_to_look_like_one`
/// passed throughout, because every local case it named was a literal.
///
/// `.localhost` is reserved for loopback by RFC 6761. `.local` is mDNS, so a
/// name on somebody's own network rather than this machine — refused for the
/// same reason and with the same sentence, because the distinction does not
/// change what they have to type instead.
fn local_name(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    host == "localhost"
        || host == "localhost.localdomain"
        || host == "ip6-localhost"
        || host == "ip6-loopback"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
}

/// The names a cloud hands its own instances, which are not endpoints.
fn metadata_name(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    host == "metadata"
        || host == "metadata.google.internal"
        || host == "metadata.goog"
        || host == "instance-data"
        || host.ends_with(".internal")
}

/// Why this address is not one the control plane will fetch from, if it isn't.
///
/// Said in words rather than returned as a bool, because the sentence goes to
/// whoever typed the URL and "that is a private address" is actionable where
/// "refused" is not.
///
/// **Allow-list for v6, deny-list for v4.** There is far more v6 address space
/// than there are blocks anybody has enumerated, so everything outside
/// `2000::/3` is refused and the special-purpose blocks inside it are refused
/// by name.
fn out_of_bounds(address: IpAddr, relaxed: bool) -> Option<&'static str> {
    if address.is_loopback() {
        return match relaxed {
            true => None,
            false => Some("this machine, which is not an endpoint Firetower will fetch from"),
        };
    }
    match address {
        IpAddr::V4(v4) => {
            let [a, b, c, d] = v4.octets();
            // Azure's wire server, which is its metadata service under
            // another address.
            if (a, b, c, d) == (168, 63, 129, 16) {
                return Some("a metadata service");
            }
            match (a, b) {
                (0, _) => Some("this network"),
                (10, _) => Some("a private address"),
                (100, 64..=127) => Some("shared address space"),
                (169, 254) => Some("a link-local address"),
                (172, 16..=31) => Some("a private address"),
                (192, 168) => Some("a private address"),
                (198, 18 | 19) => Some("a benchmarking address"),
                (224..=239, _) => Some("a multicast address"),
                (240..=255, _) => Some("a reserved address"),
                (192, 0) if c == 0 || c == 2 => Some("a reserved address"),
                (192, 88) if c == 99 => Some("a reserved address"),
                (198, 51) if c == 100 => Some("a documentation address"),
                (203, 0) if c == 113 => Some("a documentation address"),
                _ => None,
            }
        }
        IpAddr::V6(v6) => {
            // An IPv4 address wearing a v6 hat is still that address.
            if let Some(v4) = v6.to_ipv4_mapped() {
                return out_of_bounds(IpAddr::V4(v4), relaxed);
            }
            let segments = v6.segments();
            // Everything that is not global unicast.
            if segments[0] & 0xe000 != 0x2000 {
                return Some("an address outside the global unicast range");
            }
            match (segments[0], segments[1]) {
                (0x2001, 0x0000) => Some("a Teredo address"),
                (0x2001, 0x0002) => Some("a benchmarking address"),
                (0x2001, 0x0db8) => Some("a documentation address"),
                (0x2001, s) if (0x0020..=0x002f).contains(&s) => Some("a reserved address"),
                (0x2002, _) => Some("a 6to4 address"),
                (0x3fff, _) => Some("a documentation address"),
                _ => None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn it_reads_an_openai_shaped_answer() {
        let answer = json!({"object": "list", "data": [
            {"id": "venice-uncensored", "object": "model"},
            {"id": "qwen3-4b", "name": "Qwen3 4B"},
            {"id": "   "},
            {"object": "model"},
        ]});
        let models = read(&answer);
        assert_eq!(models.len(), 2);
        // No name, so the id stands in for one rather than a blank row.
        assert_eq!(models[0].name, "venice-uncensored");
        assert_eq!(models[1].name, "Qwen3 4B");
    }

    /// **A model that cannot call a tool cannot be a coding agent**, and
    /// OpenRouter says which those are. 55 of its 424 are in that state.
    #[test]
    fn a_model_that_cannot_call_a_tool_is_not_offered() {
        let answer = json!({"data": [
            {"id": "good/one", "supported_parameters": ["max_tokens", "tools"]},
            {"id": "mistralai/pixtral-large-2502", "supported_parameters": ["max_tokens", "top_p"]},
            {"id": "scaledown/summarize", "supported_parameters": ["max_tokens"]},
            {"id": "good/two", "supported_parameters": ["tools", "temperature"]},
        ]});
        let ids: Vec<String> = read(&answer).into_iter().map(|m| m.id).collect();
        assert_eq!(ids, vec!["good/one", "good/two"]);
    }

    /// **An absent field is not a "no".** A custom endpoint says nothing about
    /// parameters, and inventing a filter for it would empty a picker on a
    /// connection that works perfectly well.
    #[test]
    fn an_endpoint_that_says_nothing_about_parameters_keeps_everything() {
        let answer = json!({"data": [{"id": "venice-uncensored"}, {"id": "qwen3-4b"}]});
        assert_eq!(read(&answer).len(), 2);
        // And a mixed list is judged per model rather than wholesale: the one
        // that said nothing stays, the one that said no goes.
        let mixed = json!({"data": [
            {"id": "quiet"},
            {"id": "speaks", "supported_parameters": ["tools"]},
            {"id": "refuses", "supported_parameters": ["max_tokens"]},
        ]});
        let ids: Vec<String> = read(&mixed).into_iter().map(|m| m.id).collect();
        assert_eq!(ids, vec!["quiet", "speaks"]);
    }

    /// **A filter that empties the list is worse than no filter.** A
    /// connection with no models cannot start a session at all, which is a
    /// worse answer than models somebody can judge for themselves.
    #[test]
    fn a_filter_never_empties_a_list_that_had_something_in_it() {
        let answer = json!({"data": [
            {"id": "a", "supported_parameters": ["max_tokens"]},
            {"id": "b", "supported_parameters": ["temperature"]},
        ]});
        assert_eq!(read(&answer).len(), 2);
        // Still nothing from nothing, which is a finding rather than a bug.
        assert!(read(&json!({"data": []})).is_empty());
    }

    #[test]
    fn it_reads_a_bare_list_too() {
        let models = read(&json!([{"id": "a"}, {"id": "b"}]));
        assert_eq!(models.len(), 2);
    }

    /// Told nothing is an answer. Nothing is invented to fill the list.
    #[test]
    fn nothing_is_nothing() {
        assert!(read(&json!({"data": []})).is_empty());
        assert!(read(&json!({"error": "no"})).is_empty());
    }

    /// A local endpoint that answers `headers`, then streams forever when
    /// `endless`. No fence in the way: these exercise [`within_bounds`]
    /// itself rather than the URL policy above it.
    async fn stub(headers: &'static str, endless: bool) -> (String, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let serving = tokio::spawn(async move {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let mut request = [0u8; 2048];
            let _ = stream.read(&mut request).await;
            if stream.write_all(headers.as_bytes()).await.is_err() || !endless {
                return;
            }
            // 64 kB at a time, for as long as anybody is reading.
            let filler = vec![b'a'; 64 * 1024];
            let header = format!("{:x}\r\n", filler.len()).into_bytes();
            loop {
                if stream.write_all(&header).await.is_err()
                    || stream.write_all(&filler).await.is_err()
                    || stream.write_all(b"\r\n").await.is_err()
                {
                    return;
                }
            }
        });
        (format!("http://{address}/models"), serving)
    }

    async fn fetched(url: &str) -> reqwest::Response {
        reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .get(url)
            .send()
            .await
            .unwrap()
    }

    /// **An endpoint cannot spend the control plane's memory.**
    ///
    /// Chunked, no declared length, and it never stops. Buffering first and
    /// checking after — which is what this used to do — never reaches the
    /// check: asserted directly, by reading the same answer both ways. The
    /// old way does not come back inside ten seconds; the new way refuses
    /// well inside it.
    ///
    /// The control plane is shared by every session on the installation, so
    /// this is one person's connection setting reaching all of them.
    #[tokio::test]
    async fn an_endless_answer_is_refused_rather_than_buffered() {
        let headers = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                       Transfer-Encoding: chunked\r\n\r\n";

        // The instrument first: the read this replaced, against the same
        // endpoint, does not terminate. Without this the assertion below
        // would also pass on an endpoint that simply answered quickly.
        let (url, serving) = stub(headers, true).await;
        let buffered = tokio::time::timeout(Duration::from_secs(10), fetched(&url).await.bytes());
        assert!(
            buffered.await.is_err(),
            "the endless endpoint ended by itself, so this test proves nothing"
        );
        serving.abort();

        let (url, serving) = stub(headers, true).await;
        let refused =
            tokio::time::timeout(Duration::from_secs(30), within_bounds(fetched(&url).await))
                .await
                .expect("reading an endless answer never came back: the bound is not bounding it")
                .expect_err("an endless answer was read to the end");
        serving.abort();
        assert_eq!(
            refused.to_string(),
            "that endpoint sent more than Firetower will read"
        );
        assert!(matches!(refused, Refused::Unreachable(_)), "{refused}");
    }

    /// A declared length over the limit is refused before the body is read.
    #[tokio::test]
    async fn a_declared_length_over_the_limit_is_refused_unread() {
        let (url, serving) = stub(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
             Content-Length: 99999999\r\n\r\n",
            false,
        )
        .await;
        let refused = within_bounds(fetched(&url).await).await.unwrap_err();
        serving.abort();
        assert_eq!(
            refused.to_string(),
            "that endpoint sent more than Firetower will read"
        );
    }

    /// And an answer of an ordinary size still arrives whole.
    #[tokio::test]
    async fn an_answer_within_the_limit_is_read_whole() {
        let (url, serving) = stub(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
             Content-Length: 28\r\n\r\n{\"data\":[{\"id\":\"venice-x\"}]}",
            false,
        )
        .await;
        let body = within_bounds(fetched(&url).await).await.unwrap();
        serving.abort();
        assert_eq!(body.len(), 28, "{}", String::from_utf8_lossy(&body));
        let parsed: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(read(&parsed)[0].id, "venice-x");
    }

    fn out_of_bounds_strict(address: &str) -> Option<&'static str> {
        out_of_bounds(address.parse().unwrap(), false)
    }

    #[test]
    fn the_places_a_url_may_not_point() {
        // The one this exists for.
        assert!(out_of_bounds_strict("169.254.169.254").is_some());
        assert!(out_of_bounds_strict("10.0.0.1").is_some());
        assert!(out_of_bounds_strict("192.168.1.1").is_some());
        assert!(out_of_bounds_strict("172.16.0.1").is_some());
        assert!(out_of_bounds_strict("100.64.0.1").is_some());
        assert!(out_of_bounds_strict("fe80::1").is_some());
        assert!(out_of_bounds_strict("fd00::1").is_some());
        // A private address in a v6 wrapper is still private.
        assert!(out_of_bounds_strict("::ffff:10.0.0.1").is_some());
        // Azure's wire server, which is its metadata service by another name.
        assert!(out_of_bounds_strict("168.63.129.16").is_some());
        assert!(out_of_bounds_strict("127.0.0.1").is_some());
        assert!(out_of_bounds_strict("0.0.0.0").is_some());
        assert!(out_of_bounds_strict("224.0.0.1").is_some());
        assert!(out_of_bounds_strict("240.0.0.1").is_some());
        assert!(out_of_bounds_strict("198.18.0.1").is_some());
        assert!(out_of_bounds_strict("192.0.2.1").is_some());
        assert!(out_of_bounds_strict("203.0.113.1").is_some());
        assert!(out_of_bounds_strict("1.1.1.1").is_none());
        assert!(out_of_bounds_strict("2606:4700::1111").is_none());
    }

    /// The strict policy, which is what runs unless somebody has deliberately
    /// set [`LOOPBACK_ALLOWED`] for local development.
    #[test]
    fn a_base_url_has_to_look_like_one() {
        if std::env::var_os(LOOPBACK_ALLOWED).is_some() {
            return;
        }
        assert!(check_url("https://api.venice.ai/api/v1").is_ok());
        assert!(check_url("https://api.venice.ai:443/api/v1").is_ok());
        assert!(check_url("api.venice.ai/v1").is_err());
        assert!(check_url("ftp://api.venice.ai/v1").is_err());
        assert!(check_url("http://api.venice.ai/v1").is_err());
        assert!(check_url("https://user:pw@api.venice.ai/v1").is_err());
        // A key in a query parameter is a key in every log on the way.
        assert!(check_url("https://api.venice.ai/v1?key=sk-abc").is_err());
        assert!(check_url("https://api.venice.ai:8443/v1").is_err());
        assert!(check_url("").is_err());
        // **An address typed as digits is judged here**, before a row exists
        // for it. The fetch would have refused it either way; what this stops
        // is a stored connection pointing somewhere Firetower will never go.
        assert!(check_url("https://169.254.169.254/v1").is_err());
        assert!(check_url("https://10.0.0.1/v1").is_err());
        assert!(check_url("https://[::1]/v1").is_err());
        assert!(check_url("https://metadata.google.internal/v1").is_err());
        assert!(check_url("https://1.1.1.1/v1").is_ok());

        // **The same addresses spelled so they do not look like addresses.**
        // The URL parser normalises every one of these to the dotted form
        // before `host_str` is read, so the range check sees what was meant
        // rather than what was typed — asserted because that is a property of
        // the parser rather than of anything written here, and a parser that
        // stopped doing it would open the whole fence quietly.
        for spelled in [
            "https://2130706433/v1",               // 127.0.0.1, decimal
            "https://0x7f.0.0.1/v1",               // hex
            "https://0177.0.0.1/v1",               // octal
            "https://2852039166/v1",               // 169.254.169.254, decimal
            "https://169.254.169.254./v1",         // a trailing dot
            "https://[::ffff:169.254.169.254]/v1", // v4 in a v6 wrapper
            "https://metadata.google.internal./v1",
        ] {
            assert!(check_url(spelled).is_err(), "{spelled} was allowed");
        }

        // A backslash is a slash to the URL parser, so the host here really
        // is Venice and the `@` is part of the path. Allowed, and correctly:
        // this is the case that looks like credentials in the authority and
        // is not.
        assert!(check_url("https://api.venice.ai\\@evil.example/v1").is_ok());

        // **A name that can only mean the machine it is typed on.** This
        // check used to judge addresses typed as digits and nothing else, so
        // `localhost` — which is the same address spelled as a word — went
        // through, was stored as a working connection, and failed later with
        // nothing on screen saying why. The test above it passed throughout,
        // because every local case it names is a literal.
        for local in [
            "https://localhost/v1",
            "https://localhost./v1",
            "https://LOCALHOST/v1",
            "https://localhost.localdomain/v1",
            "https://api.localhost/v1",
            "https://ip6-localhost/v1",
            "https://my-gateway.local/v1",
        ] {
            assert!(check_url(local).is_err(), "{local} was accepted");
        }

        // And the reason says what to do about it, rather than naming the
        // rule that refused it.
        let why = check_url("https://localhost/v1").unwrap_err();
        assert!(
            why.contains("Firetower"),
            "a refusal has to say who cannot reach it: {why}"
        );
    }

    #[test]
    fn a_name_a_cloud_answers_for_itself_is_not_an_endpoint() {
        assert!(metadata_name("metadata.google.internal"));
        assert!(metadata_name("METADATA.GOOGLE.INTERNAL."));
        assert!(metadata_name("instance-data"));
        assert!(metadata_name("anything.internal"));
        assert!(!metadata_name("api.venice.ai"));
    }

    /// v6 is an allow-list, because there is more of it than anybody has
    /// enumerated. Only global unicast, minus the blocks inside it that are
    /// not somebody's server.
    #[test]
    fn only_global_unicast_v6() {
        assert!(out_of_bounds_strict("2606:4700::1111").is_none());
        assert!(out_of_bounds_strict("::1").is_some());
        assert!(out_of_bounds_strict("fe80::1").is_some());
        assert!(out_of_bounds_strict("fc00::1").is_some());
        assert!(out_of_bounds_strict("ff02::1").is_some());
        assert!(out_of_bounds_strict("2001:db8::1").is_some());
        assert!(out_of_bounds_strict("2002::1").is_some());
        assert!(out_of_bounds_strict("2001::1").is_some());
        assert!(out_of_bounds_strict("3fff::1").is_some());
    }

    #[tokio::test]
    async fn a_url_with_a_password_in_it_is_refused() {
        let url = reqwest::Url::parse("https://user:secret@example.com/v1/models").unwrap();
        let refused = checked(&url).await.unwrap_err();
        assert!(matches!(refused, Refused::Url(_)), "{refused}");
    }

    /// **Which refusal it is decides whether the connection is stored.**
    ///
    /// `api::accounts::discover` keeps a connection standing when the
    /// endpoint merely could not be reached, because a self-hosted server the
    /// worker can reach is the ordinary case. It refuses one whose URL the
    /// policy rules out, because that is permanent and the person can act on
    /// it. So these two have to arrive as different variants, and a local
    /// name has to be the second — which is the whole of why
    /// `https://localhost/v1` was stored as connected.
    #[tokio::test]
    async fn a_local_name_is_a_refused_url_and_not_an_unreachable_one() {
        if std::env::var_os(LOOPBACK_ALLOWED).is_some() {
            return;
        }
        let refused = models("https://localhost/v1", "k").await.unwrap_err();
        assert!(
            matches!(refused, Refused::Url(_)),
            "a local name has to be refused as a URL, or the connection is stored: {refused}"
        );
        assert_eq!(
            refused.to_string(),
            "Firetower cannot reach localhost. It connects from its own server, \
             so use an address reachable from the internet."
        );
    }

    #[tokio::test]
    async fn only_http_and_https() {
        let url = reqwest::Url::parse("file:///etc/passwd").unwrap();
        assert!(matches!(checked(&url).await.unwrap_err(), Refused::Url(_)));
    }

    /// A model listed twice is listed once, and **no model is ever lost**.
    ///
    /// The second half is the one worth asserting. A collapse that drops a
    /// row whose base is not on the list deletes a model somebody could have
    /// run — on a real OpenRouter key that is five of them, all `:free` with
    /// no paid form, and they are the whole reason the rule asks whether the
    /// base exists rather than whether the id has a colon in it.
    #[test]
    fn a_variant_folds_into_its_base_and_an_orphan_does_not() {
        let listed = |ids: &[&str]| {
            serde_json::json!({
                "data": ids.iter().map(|id| serde_json::json!({"id": id})).collect::<Vec<_>>()
            })
        };
        let ids = |models: &[Model]| models.iter().map(|m| m.id.clone()).collect::<Vec<_>>();

        let offered = read(&listed(&[
            "deepseek/v4.1-flash",
            "deepseek/v4.1-flash:batch",
            "deepseek/v4.1-flash:tee",
            "google/gemma-4:free",
            "google/gemma-4",
            // No plain form anywhere on the list. Kept, or it is gone.
            "baidu/ernie-5.5-flash-preview:free",
            "~recursive/flint-latest:free",
        ]));
        assert_eq!(
            ids(&offered),
            [
                "deepseek/v4.1-flash",
                "google/gemma-4",
                "baidu/ernie-5.5-flash-preview:free",
                "~recursive/flint-latest:free",
            ]
        );

        // Nothing invented, and every model that was listed is still reachable
        // — either as itself or as the base it folded into.
        let every = [
            "a/one",
            "a/one:batch",
            "a/two:free",
            "b/three",
            "b/three:tee",
            "c/four:batch",
        ];
        let offered = ids(&read(&listed(&every)));
        for id in every {
            let base = id.split_once(':').map_or(id, |(base, _)| base);
            assert!(
                offered.contains(&id.to_string()) || offered.contains(&base.to_string()),
                "{id} is reachable as neither itself nor {base}: {offered:?}"
            );
        }
        assert_eq!(offered, ["a/one", "a/two:free", "b/three", "c/four:batch"]);
    }

    /// The order a provider listed them in is the order they are offered.
    ///
    /// Not a ranking: this list is the provider's and Firetower does not sort
    /// a list it did not write. Folding duplicates out must not quietly
    /// become a reordering either.
    #[test]
    fn collapsing_does_not_reorder_what_is_left() {
        let listed = serde_json::json!({"data": [
            {"id": "z/last"}, {"id": "z/last:batch"}, {"id": "a/first"},
        ]});
        let offered = read(&listed);
        assert_eq!(
            offered.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            ["z/last", "a/first"]
        );
    }
}
