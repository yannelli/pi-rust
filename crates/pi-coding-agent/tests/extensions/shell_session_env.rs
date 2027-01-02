//! Shell tools from `createBashTool()` get the session's `PI_*` variables before the spawn hook,
//! and `exposeSessionEnvironment: false` leaves them out along with their prompt guidelines.

use crate::extensions::harness::{Setup, harness};

const PROBE: &str = r#"import { createBashTool, createBashToolDefinition } from "@earendil-works/pi-coding-agent";

const run = async (cwd, options) => {
	let hooked;
	const tool = createBashTool(cwd, { ...options, spawnHook: (ctx) => { hooked = ctx.env.PI_SESSION_ID ?? "unset"; return ctx; } });
	const result = await tool.execute("call", { command: 'printf "%s" "${PI_SESSION_ID-unset}"' });
	return { output: result.content.map((block) => block.text).join(""), hooked };
};

export default function (pi) {
	pi.registerCommand("probe", {
		handler: async (_args, ctx) => {
			pi.appendEntry("probe", {
				exposed: await run(ctx.cwd, {}),
				hidden: await run(ctx.cwd, { exposeSessionEnvironment: false }),
				guidelines: [
					createBashToolDefinition(ctx.cwd).promptGuidelines?.length > 0,
					createBashToolDefinition(ctx.cwd, { exposeSessionEnvironment: false }).promptGuidelines ?? null,
				],
			});
		},
	});
}
"#;

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn extension_bash_tools_see_the_session_environment() {
    let h =
        harness(Setup { files: vec![("probe.ts", PROBE.into())], load: vec!["probe.ts"], ..Setup::default() }).await;
    assert_eq!(h.errors(), Vec::<String>::new());
    h.session.prompt("/probe", Vec::new()).await.unwrap();
    let entries = h.entries();
    let data = &entries.iter().find(|entry| entry["customType"] == "probe").expect("probe entry")["data"];
    let id = h.session.session_id();
    assert_eq!(data["exposed"]["output"], id, "{data}");
    assert_eq!(data["exposed"]["hooked"], id, "{data}");
    assert_eq!(data["hidden"]["output"], "unset", "{data}");
    assert_eq!(data["hidden"]["hooked"], "unset", "{data}");
    assert_eq!(data["guidelines"], serde_json::json!([true, null]), "{data}");
}
