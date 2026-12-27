use super::source::is_exact_version;
use super::{InstalledPackage, MarketplaceEntry, MarketplaceIndex, ParsedSource, parse_source};

/// Match the installed npm version against explicit parity claims in the verified index.
pub(crate) fn native_port<'a>(
    index: &'a MarketplaceIndex,
    installed: &[InstalledPackage],
    source: &str,
    name: &str,
    version: &str,
    target: &str,
) -> Option<&'a MarketplaceEntry> {
    let ParsedSource::Npm(npm) = parse_source(source) else { return None };
    if name.is_empty() || npm.name != name || !is_exact_version(version) || !npm.accepts(version) {
        return None;
    }

    let spec = format!("{name}@{version}");
    let mut ports = index.extensions.iter().filter(|entry| {
        entry.npm_parity.contains(&spec)
            && entry.platforms.iter().any(|platform| platform == target)
            && index.asset(entry, target).is_some()
    });
    let port = ports.next()?;
    if ports.next().is_some() || installed.iter().any(|package| package.name == port.name) {
        return None;
    }
    Some(port)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const TARGET: &str = "x86_64-unknown-linux-musl";

    fn index() -> MarketplaceIndex {
        serde_json::from_value(json!({
            "schemaVersion": 1, "repository": "test/extensions", "tag": "v2.0.0",
            "protocolVersion": 1, "minPiVersion": "0.1.0",
            "binaries": { "pi-rust-ext": { TARGET: { "url": "ext.tgz", "size": 1, "sha256": "a".repeat(64) } } },
            "extensions": [{
                "name": "zentui", "version": "2.0.0", "binary": "pi-rust-ext", "platforms": [TARGET],
                "npmParity": ["pi-zentui@0.36.0", "@scope/pkg@1.2.0"]
            }]
        }))
        .unwrap()
    }

    #[test]
    fn matches_exact_installed_versions_for_plain_and_scoped_sources() {
        let index = index();
        for (source, name, version) in [
            ("npm:pi-zentui", "pi-zentui", "0.36.0"),
            ("npm:pi-zentui@0.36.0", "pi-zentui", "0.36.0"),
            ("npm:@scope/pkg@^1", "@scope/pkg", "1.2.0"),
        ] {
            assert_eq!(native_port(&index, &[], source, name, version, TARGET), index.entry("zentui"), "{source}");
        }
    }

    #[test]
    fn rejects_non_npm_sources_and_mismatched_manifests() {
        let index = index();
        for (source, name, version) in [
            ("./pi-zentui", "pi-zentui", "0.36.0"),
            ("marketplace:zentui", "pi-zentui", "0.36.0"),
            ("npm:other", "pi-zentui", "0.36.0"),
            ("npm:@scope/pkg@^2", "@scope/pkg", "1.2.0"),
            ("npm:@scope/pkg@^1", "@scope/pkg", "1.2.1"),
            ("npm:pi-zentui@0.36.0", "pi-zentui", "0.35.0"),
        ] {
            assert!(native_port(&index, &[], source, name, version, TARGET).is_none(), "{source}");
        }
    }

    fn zentui<'a>(index: &'a MarketplaceIndex, installed: &[InstalledPackage]) -> Option<&'a MarketplaceEntry> {
        native_port(index, installed, "npm:pi-zentui", "pi-zentui", "0.36.0", TARGET)
    }

    #[test]
    fn never_infers_parity_from_metadata_or_ranges() {
        let mut index = index();
        let entry = &mut index.extensions[0];
        entry.name = "pi-zentui".into();
        entry.description = "Native port of pi-zentui@0.36.0".into();
        entry.version = "0.36.0".into();
        entry.npm_parity.clear();
        assert!(zentui(&index, &[]).is_none());
        index.extensions[0].npm_parity = vec!["npm:pi-zentui@0.36.0".into(), "pi-zentui@^0.36.0".into()];
        assert!(zentui(&index, &[]).is_none());
        assert!(native_port(&index, &[], "npm:pi-zentui", "pi-zentui", "^0.36.0", TARGET).is_none());
    }

    #[test]
    fn requires_both_platform_and_binary_asset() {
        let mut index = index();
        index.extensions[0].platforms.clear();
        assert!(zentui(&index, &[]).is_none());
        index.extensions[0].platforms.push(TARGET.into());
        index.binaries.clear();
        assert!(zentui(&index, &[]).is_none());
    }

    #[test]
    fn skips_installed_and_competing_ports() {
        let mut index = index();
        let installed = [InstalledPackage {
            name: "zentui".into(),
            tag: "v1.0.0".into(),
            version: "1.0.0".into(),
            pinned: true,
            target: TARGET.into(),
            binary_path: Default::default(),
            path: Default::default(),
        }];
        assert!(zentui(&index, &installed).is_none());
        let mut competitor = index.extensions[0].clone();
        competitor.name = "another-port".into();
        index.extensions.push(competitor);
        assert!(zentui(&index, &[]).is_none());
        assert!(zentui(&index, &installed).is_none());
    }
}
