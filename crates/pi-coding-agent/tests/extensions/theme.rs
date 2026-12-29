//! The global theme symbols upstream's `setGlobalTheme` publishes for extensions.

use serde_json::json;

use crate::extensions::harness::{Setup, harness};

#[tokio::test(flavor = "multi_thread")]
async fn extensions_read_the_current_theme_from_the_global_symbols() {
    let extension = r#"export default function (pi) {
	const keys = ["@earendil-works/pi-coding-agent:theme", "@mariozechner/pi-coding-agent:theme"].map((key) => Symbol.for(key));
	// A bundled copy of upstream's `theme` proxy forwards every call with itself as `this`.
	const forwarded = (key) => new Proxy({}, { get: (_target, prop) => globalThis[key][prop] });
	const read = (theme) => {
		try {
			return [theme.fg("accent", "x"), theme.bg("selectedBg", "x"), theme.getFgAnsi("accent"), theme.getColorMode()];
		} catch (error) {
			return String(error);
		}
	};
	pi.registerCommand("theme-global", { handler: async () => {
		const name = globalThis[keys[0]]?.name ?? null;
		const reads = keys.flatMap((key) => [read(globalThis[key]), read(forwarded(key))]);
		globalThis[keys[0]] = { fg: () => "replaced" };
		pi.appendEntry("theme-global", { name, reads, after: read(globalThis[keys[0]]) });
	} });
}
"#;
    let h = harness(Setup {
        files: vec![("theme-global.ts", extension.into())],
        load: vec!["theme-global.ts"],
        ..Setup::default()
    })
    .await;
    h.session.prompt("/theme-global", Vec::new()).await.unwrap();
    let entries = h.entries();
    let data = &entries.iter().find(|entry| entry["customType"] == "theme-global").expect("theme entry")["data"];
    assert!(data["name"].is_string(), "{data}");
    let first = &data["reads"][0];
    let accent = first[0].as_str().unwrap_or_default();
    assert!(accent.starts_with("\x1b[") && accent.ends_with("x\x1b[39m"), "{data}");
    assert!(first[1].as_str().is_some_and(|bg| bg.ends_with("x\x1b[49m")), "{data}");
    assert!(["truecolor", "256color"].contains(&first[3].as_str().unwrap_or_default()), "{data}");
    assert_eq!(data["reads"], json!([first, first, first, first]), "{data}");
    assert_eq!(&data["after"], first, "{data}");
}
