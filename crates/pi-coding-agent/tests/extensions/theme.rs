//! The global theme symbols upstream's `setGlobalTheme` publishes for extensions.

use crate::extensions::harness::{Setup, harness};

#[tokio::test(flavor = "multi_thread")]
async fn extensions_read_the_current_theme_from_the_global_symbols() {
    let extension = r#"export default function (pi) {
	const key = Symbol.for("@earendil-works/pi-coding-agent:theme");
	const old = Symbol.for("@mariozechner/pi-coding-agent:theme");
	pi.registerCommand("theme-global", { handler: async () => {
		const theme = globalThis[key];
		globalThis[key] = { fg: () => "replaced" };
		pi.appendEntry("theme-global", {
			name: theme?.name ?? null,
			accent: theme?.fg("accent", "x") ?? null,
			old: globalThis[old]?.fg("accent", "x") ?? null,
			after: globalThis[key].fg("accent", "x"),
		});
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
    let accent = data["accent"].as_str().unwrap_or_default();
    assert!(data["name"].is_string(), "{data}");
    assert!(accent.starts_with("\x1b[") && accent.ends_with("x\x1b[39m"), "{data}");
    assert_eq!((&data["old"], &data["after"]), (&data["accent"], &data["accent"]), "{data}");
}
