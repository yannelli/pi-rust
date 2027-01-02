//! Which reads count as implementation source in the documentation audit.

use std::path::Path;

use pi_evals::evals::documentation_audit::is_implementation_source;

#[test]
fn counts_only_rust_files_under_a_crate_src() {
    let crates = Path::new("/repo/crates");
    assert!(is_implementation_source(Path::new("/repo/crates/pi-coding-agent/src/main.rs"), crates));
    assert!(is_implementation_source(Path::new("/repo/crates/pi-ai/src/providers/faux.rs"), crates));
    assert!(!is_implementation_source(Path::new("/repo/crates/pi-evals/tests/report.rs"), crates));
    assert!(!is_implementation_source(Path::new("/repo/crates/pi-evals/evals/smoke.eval.rs"), crates));
    assert!(!is_implementation_source(Path::new("/repo/crates/pi-ai/src/models.json"), crates));
    assert!(!is_implementation_source(Path::new("/repo/crates/lib.rs"), crates));
    assert!(!is_implementation_source(Path::new("/repo/xtask/src/main.rs"), crates));
}
