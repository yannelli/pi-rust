//! `process.binding` follows Node 22's allow list, DEP0111 warnings, legacy wrappers and binding shapes.
//! `node fixtures/node_dns_owned/oracle.cjs fixtures/node_process_binding/binding.js binding.json` rechecks the
//! golden against Node.

use crate::common;

use common::*;
use serde_json::{Value, json};

const BODY: &str = include_str!("fixtures/node_process_binding/binding.js");
const NODE: &str = include_str!("fixtures/node_process_binding/binding.json");

/// Binding values backed by Node's C++ state or build that this runtime cannot back, as UNSUPPORTED_APIS
/// lists. Each is a getter that throws ERR_PI_UNSUPPORTED; "*" stands for every value of the binding.
const UNSUPPORTED_VALUES: &[(&str, &str)] = &[
    ("async_wrap", "async_hook_fields async_id_fields execution_async_resources async_ids_stack constants Providers"),
    ("contextify", "constants"),
    ("crypto", "*"),
    ("fs", "kFsStatsFieldsNumber kUsePromises statValues bigintStatValues statFsValues bigintStatFsValues"),
    ("inspector", "console"),
    ("stream_wrap", "streamBaseState"),
    ("tls_wrap", "HAVE_SSL_TRACE"),
    ("url", "urlComponents"),
    ("v8", "*"),
    ("zlib", "ZLIB_VERSION"),
];

fn unsupported(binding: &str, member: &str, kind: &str) -> bool {
    UNSUPPORTED_VALUES.iter().any(|(name, members)| {
        *name == binding && (*members == "*" && kind != "function" || members.split(' ').any(|known| known == member))
    })
}

/// Node's golden as this runtime should match it: unsupported values are throwing getters, and
/// `natives` lists public modules including `_http_common` but not Node's other private modules.
fn expected() -> Value {
    let mut expected: Value = serde_json::from_str(NODE).unwrap();
    // The fixture was recorded on Linux. libuv uses its own errno values on Windows.
    #[cfg(windows)]
    {
        use windows_sys::Win32::Networking::WinSock::{AI_ADDRCONFIG, AI_V4MAPPED};
        expected["values"]["uv"][0] = json!(-4058);
        expected["values"]["cares"][0] = json!(AI_ADDRCONFIG);
        expected["values"]["cares"][1] = json!(AI_V4MAPPED);
    }
    #[cfg(unix)]
    {
        expected["values"]["cares"][0] = json!(libc::AI_ADDRCONFIG);
        expected["values"]["cares"][1] = json!(libc::AI_V4MAPPED);
    }
    for entry in expected["bindings"].as_array_mut().unwrap() {
        let name = entry[0].as_str().unwrap().to_owned();
        let Some(keys) = entry[1].get_mut("keys").and_then(Value::as_array_mut) else { continue };
        if name == "natives" {
            keys.retain(|key| {
                !key.as_str().is_some_and(|key| {
                    key.starts_with("internal/") || (key.starts_with('_') && !key.starts_with("_http_common:"))
                })
            });
        }
        for key in keys {
            let (member, kind) = key.as_str().unwrap().split_once(':').unwrap();
            if unsupported(&name, member, kind) {
                *key = Value::String(format!("{member}:getter"));
            }
        }
    }
    expected
}

#[tokio::test]
async fn process_binding_matches_node() {
    let (_dir, root) = tempdir();
    let (runtime, capture) = runtime(&root);
    let actual = run_cjs_within(&runtime, &root, BODY, 20).await;
    let expected = expected();
    let actual_bindings = actual["bindings"].as_array().unwrap();
    let expected_bindings = expected["bindings"].as_array().unwrap();
    for (actual, expected) in actual_bindings.iter().zip(expected_bindings) {
        assert_eq!(actual, expected, "binding differs from Node 22");
    }
    assert_eq!(actual_bindings.len(), expected_bindings.len());
    assert_same_keys(&actual["values"], &expected["values"]);
    assert_same_keys(&actual, &expected);
    assert!(capture.uncaught.lock().unwrap().is_empty(), "{:?}", capture.uncaught.lock().unwrap());
}

#[tokio::test]
async fn unsupported_binding_values_throw() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let pairs: Vec<(&str, &str)> = UNSUPPORTED_VALUES
        .iter()
        .flat_map(|(name, members)| members.split(' ').map(move |member| (*name, member)))
        .filter(|(_, member)| *member != "*")
        .chain([
            ("crypto", "kKeyTypeSecret"),
            ("crypto", "EVP_PKEY_ED25519"),
            ("v8", "kHeapSpaces"),
            ("v8", "detailLevel"),
        ])
        .collect();
    let body = format!(
        "process.on('warning', () => {{}});\nreturn {}.map(([name, member]) => {{ try {{ return [name, member, \
         process.binding(name)[member]]; }} catch (error) {{ return error.code; }} }});",
        json!(pairs)
    );
    let codes = run_cjs_within(&runtime, &root, &body, 20).await;
    assert_eq!(codes, json!(vec!["ERR_PI_UNSUPPORTED"; pairs.len()]));
}
