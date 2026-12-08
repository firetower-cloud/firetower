//! **The one file in this crate allowed to write a supplier's name**, because
//! it is the list of names nothing else may write.
//!
//! This control plane is open source. Renting is a Firetower Cloud service:
//! the account, the token and the driver all live on the other side of
//! [`CloudSupplier`](super::CloudSupplier), which carries a tenant credential
//! and nothing else. A driver on this side would publish which supplier is
//! behind a rented machine, its part numbers, and — sitting next to the
//! catalogue — the margin on every tier.
//!
//! This is not hypothetical. A 2,118-line driver for one provider lived in
//! this module, with a `const` ladder pairing that provider's sizes to retail
//! prices, and it reached a public branch. It was a harness for provisioning
//! real machines before the backend could make any: a reasonable thing to
//! want, and the wrong place to put it. Write that on the backend side.
//!
//! **Connecting a machine you already own is a different question** and is
//! untouched by this. That is every installation's, self-hosted or not, it is
//! `api::hosts::create_host`, and it has no supplier in it at all.

/// **Several suppliers on purpose.** A test that greps for one name tells a
/// reader which one we use; a list tells them only that we decline to say.
/// Add to it freely.
const NAMED: &[&str] = &[
    "hetzner",
    "hcloud",
    "scaleway",
    "digitalocean",
    "linode",
    "vultr",
    "ovh",
    "equinix",
    "fly.io",
    "e2b.dev",
];

/// No supplier is named anywhere in `machines`, which is where one would be
/// added.
///
/// The desktop has the matching assertion over its own strings, in
/// `rent-a-machine.test.tsx`.
#[test]
fn machines_names_no_provider() {
    // `CARGO_MANIFEST_DIR`, not `file!()`: the latter is relative to the
    // workspace root and a test runs from the crate directory.
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mine = std::path::Path::new(file!())
        .file_name()
        .expect("this file has a name")
        .to_owned();

    let mut files = vec![src.join("machines.rs")];
    for entry in std::fs::read_dir(src.join("machines")).expect("reading the machines directory") {
        let path = entry.expect("a directory entry").path();
        // Everything but this file, which holds the list.
        if path.extension().is_some_and(|e| e == "rs")
            && path.file_name().is_some_and(|n| n != mine)
        {
            files.push(path);
        }
    }

    let read = files.len();
    for path in files {
        let source = std::fs::read_to_string(&path)
            .expect("reading a source file")
            .to_lowercase();
        for name in NAMED {
            assert!(
                !source.contains(name),
                "{} names a supplier.\n\nThis crate ships to everybody who \
                 self-hosts Firetower, and naming one here gives away which \
                 is behind a rented machine — and, beside the catalogue, what \
                 the margin on it is. The driver belongs in the backend, \
                 behind `CloudSupplier`. See the note on this file.",
                path.display()
            );
        }
    }

    // A glob that silently matched nothing would pass for ever.
    assert!(read >= 5, "only {read} files were read; the glob is wrong");
}
