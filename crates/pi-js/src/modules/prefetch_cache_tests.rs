use super::*;

#[test]
fn only_files_survive_a_restart_and_edits_take_effect_immediately() {
    let dir = tempfile::tempdir().unwrap();
    let root = &canonical(dir.path());
    let cache = root.join("cache");
    let padded = |text: &str| format!("{text}\n// {}", "x".repeat(8192));
    write(
        root,
        &[
            (
                "entry.ts",
                "import { n } from './value.ts'; import './host.js'; globalThis.result = n + require('./other.cjs') + require('./host.cjs');",
            ),
            ("value.ts", &padded("export const n: number = 1;")),
            ("other.cjs", &padded("module.exports = 2;")),
        ],
    );
    let run = |prefetch| {
        // Dropping this runtime waits for background writes, including the last one.
        let tokio = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let mut options = JsRuntimeOptions::new(root);
        options.cache_dir = Some(cache.clone());
        options.tokio = Some(tokio.handle().clone());
        let runtime = JsRuntime::new(options).unwrap();
        runtime.register_source_files([
            (root.join("host.js"), padded("export const host = true;")),
            (root.join("host.cjs"), padded("module.exports = 3;")),
        ]);
        if prefetch {
            prefetch_here(runtime.handle().shared(), root, &["entry.ts"]);
        }
        import(&runtime, root, "entry.ts")
    };
    let files = || std::fs::read_dir(&cache).unwrap().map(|f| f.unwrap().path()).collect::<Vec<_>>();
    assert_eq!(run(true), "6");
    assert_eq!(files().len(), 2, "only the two large files go to disk");
    let timestamp = std::time::SystemTime::now() - Duration::from_secs(3600);
    for path in files() {
        std::fs::File::options().write(true).open(path).unwrap().set_modified(timestamp).unwrap();
    }
    assert_eq!(run(false), "6");
    for path in files() {
        let modified = path.metadata().unwrap().modified().unwrap();
        assert!(modified.elapsed().unwrap() > Duration::from_secs(3500), "a hit does not rewrite the entry");
        std::fs::write(path, "incomplete").unwrap();
    }
    assert_eq!(run(true), "6", "a damaged entry falls back to the source");
    write(root, &[("value.ts", &padded("export const n: number = 9;"))]);
    assert_eq!(run(false), "14");
    assert_eq!(files().len(), 3, "same-size edits have distinct content keys");
}
