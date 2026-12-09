//! Writes the API contract the typed client is generated from.
//!
//! Run by `just gen`, which then hands the document to the client generator.

use utoipa::OpenApi;

fn main() -> anyhow::Result<()> {
    let doc = ft_server::ApiDoc::openapi();
    // `contract`, not `router`: the rented-machine routes are published even
    // though almost no installation serves them. `api::machines` carries the
    // argument, and `api::tests` asserts both halves — in the document, and
    // still not mounted without a supplier.
    let (_, api) = ft_server::api::contract().split_for_parts();

    // Merge the paths discovered from the handlers into the document.
    let mut merged = doc;
    merged.paths = api.paths;
    if let Some(components) = api.components {
        match merged.components.as_mut() {
            Some(existing) => existing.schemas.extend(components.schemas),
            None => merged.components = Some(components),
        }
    }

    let json = merged.to_pretty_json()?;

    // Anchored to the source tree, not to wherever this was run from. A
    // relative path here once put a second contract in a client's directory —
    // `web/api/`, in the administration site since deleted — where it went
    // stale and sat for a month because nothing reads it and nothing checked
    // it.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("the workspace root is two directories above crates/ft-server");
    std::fs::create_dir_all(root.join("api"))?;
    std::fs::write(root.join("api/openapi.json"), &json)?;
    println!("api/openapi.json · {} bytes", json.len());
    Ok(())
}
