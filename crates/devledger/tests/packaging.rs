//! Keeps the files in `packaging/` consistent with the program.
//!
//! The application id appears in the code, in three file names, inside the
//! desktop entry and the `AppStream` metadata, and in the package script. A
//! mismatch breaks the launcher icon or the software centre silently, so a
//! change to any one of them must fail here.

use std::fs;
use std::path::PathBuf;

use devledger_ui::APPLICATION_ID;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(relative: &str) -> String {
    let path = root().join(relative);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

#[test]
fn the_application_id_is_a_valid_reverse_dns_name_under_the_authors_domain() {
    assert_eq!(APPLICATION_ID, "dev.fbaldhagen.DevLedger");
    assert!(gtk4_id_is_valid(APPLICATION_ID), "{APPLICATION_ID}");
}

/// The rules of `g_application_id_is_valid`, which GTK enforces at start-up.
fn gtk4_id_is_valid(id: &str) -> bool {
    let parts: Vec<&str> = id.split('.').collect();
    id.len() <= 255
        && parts.len() >= 3
        && parts.iter().all(|part| {
            !part.is_empty()
                && !part.starts_with(|c: char| c.is_ascii_digit())
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        })
}

#[test]
fn the_desktop_entry_is_named_after_the_id_and_points_at_this_program() {
    let entry = read(&format!("packaging/{APPLICATION_ID}.desktop"));
    assert!(
        entry.contains(&format!("\nIcon={APPLICATION_ID}\n")),
        "Icon"
    );
    assert!(
        entry.contains(&format!("\nStartupWMClass={APPLICATION_ID}\n")),
        "StartupWMClass"
    );
    assert!(
        entry.contains(&format!("\nExec={}\n", env!("CARGO_PKG_NAME"))),
        "Exec must name the installed binary"
    );
}

#[test]
fn the_metainfo_names_the_same_id_licence_and_release() {
    let metainfo = read(&format!("packaging/{APPLICATION_ID}.metainfo.xml"));
    assert!(
        metainfo.contains(&format!("<id>{APPLICATION_ID}</id>")),
        "id"
    );
    assert!(
        metainfo.contains(&format!(
            "<launchable type=\"desktop-id\">{APPLICATION_ID}.desktop</launchable>"
        )),
        "launchable"
    );
    assert!(
        metainfo.contains(&format!(
            "<project_license>{}</project_license>",
            env!("CARGO_PKG_LICENSE")
        )),
        "the licence must match Cargo.toml"
    );
    assert!(
        metainfo.contains(&format!(
            "<release version=\"{}\"",
            env!("CARGO_PKG_VERSION")
        )),
        "the newest release must be this version"
    );
}

#[test]
fn the_icon_exists_under_the_id_and_is_an_svg() {
    let icon = read(&format!("packaging/icons/{APPLICATION_ID}.svg"));
    assert!(icon.contains("<svg"), "not an SVG");
    assert!(!icon.contains("<script"), "an icon must not carry script");
}

#[test]
fn the_package_script_installs_under_the_same_id() {
    let script = read("packaging/build-deb.sh");
    assert!(
        script.contains(&format!("app_id=\"{APPLICATION_ID}\"")),
        "app_id"
    );
}

#[test]
fn the_licence_file_is_the_gpl_version_3_the_manifests_promise() {
    assert_eq!(env!("CARGO_PKG_LICENSE"), "GPL-3.0-or-later");
    let text = read("LICENSE");
    assert!(text.contains("GNU GENERAL PUBLIC LICENSE"));
    assert!(text.contains("Version 3, 29 June 2007"));
}
