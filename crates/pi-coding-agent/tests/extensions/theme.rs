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

#[tokio::test(flavor = "multi_thread")]
async fn the_global_theme_keeps_its_identity_until_the_theme_changes() {
    // Interactive tests reset the process-wide theme during startup.
    const CHILD: &str = "PI_RUST_TEST_THEME_IDENTITY_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let test = "extensions::theme::the_global_theme_keeps_its_identity_until_the_theme_changes";
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let (stdout, stderr) = (String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        assert!(output.status.success() && stdout.contains(" 1 passed"), "{stdout}\n{stderr}");
        return;
    }

    let extension = r#"export default function (pi) {
	const key = Symbol.for("@earendil-works/pi-coding-agent:theme");
	const old = Symbol.for("@mariozechner/pi-coding-agent:theme");
	let cached;
	pi.registerCommand("cache", { handler: async () => {
		cached = { theme: globalThis[key], line: globalThis[key].fg("accent", "x") };
	} });
	pi.registerCommand("compare", { handler: async (label) => {
		const current = globalThis[key];
		pi.appendEntry("theme-identity", {
			label,
			name: current.name,
			same: cached.theme === current,
			shared: globalThis[old] === current,
			line: cached.line === current.fg("accent", "x"),
		});
	} });
}
"#;
    let h = harness(Setup {
        files: vec![("theme-identity.ts", extension.into())],
        load: vec!["theme-identity.ts"],
        ..Setup::default()
    })
    .await;
    pi_coding_agent::theme::set_theme("dark", false).unwrap();
    h.session.prompt("/cache", Vec::new()).await.unwrap();
    h.session.prompt("/compare hit", Vec::new()).await.unwrap();
    pi_coding_agent::theme::set_theme("light", false).unwrap();
    h.session.prompt("/compare miss", Vec::new()).await.unwrap();
    let entries = h.entries();
    let compared: Vec<_> =
        entries.iter().filter(|entry| entry["customType"] == "theme-identity").map(|entry| &entry["data"]).collect();
    assert_eq!(compared.len(), 2, "{compared:?}");
    let (hit, miss) = (compared[0], compared[1]);
    assert_eq!(hit["name"], "dark", "{hit}");
    assert_eq!((&hit["same"], &hit["shared"], &hit["line"]), (&json!(true), &json!(true), &json!(true)), "{hit}");
    assert_eq!(
        (&miss["name"], &miss["same"], &miss["shared"]),
        (&json!("light"), &json!(false), &json!(true)),
        "{miss}"
    );
    assert_eq!(miss["line"], json!(false), "{miss}");
}
