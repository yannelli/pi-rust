//! `oauth: { builtin }` of `pi.registerProvider`: the extension provider's login forwards every
//! hook of the core flow it reuses.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use pi_ai::auth::{
    AuthError, AuthInteraction, AuthResult, Credential, CredentialStore, LoginOptions, ModelAuth, OAuthAuth,
    OAuthCredential, OAuthLookup,
};
use tokio_util::sync::CancellationToken;

use crate::extensions::harness::{Setup, harness};

/// A core flow whose server-side logout fails on its first call, and whose request auth comes
/// only from `to_auth_async`.
#[derive(Default)]
struct ServerLogin {
    logouts: AtomicUsize,
}

#[async_trait]
impl OAuthAuth for ServerLogin {
    fn name(&self) -> &str {
        "Server login"
    }

    async fn login(
        &self,
        _: &dyn AuthInteraction,
        _: &LoginOptions,
        _: CancellationToken,
    ) -> AuthResult<OAuthCredential> {
        Err(AuthError::other("not used"))
    }

    async fn logout(&self, _cancel: CancellationToken) -> AuthResult<()> {
        match self.logouts.fetch_add(1, Ordering::SeqCst) {
            0 => Err(AuthError::other("account server offline")),
            _ => Ok(()),
        }
    }

    async fn refresh(&self, credential: &OAuthCredential, _: CancellationToken) -> AuthResult<OAuthCredential> {
        Ok(credential.clone())
    }

    fn to_auth(&self, _credential: &OAuthCredential) -> ModelAuth {
        ModelAuth::default()
    }

    async fn to_auth_async(&self, credential: &OAuthCredential) -> AuthResult<ModelAuth> {
        Ok(ModelAuth { api_key: Some(format!("async-{}", credential.access)), ..ModelAuth::default() })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn builtin_oauth_forwards_logout_and_async_auth_to_the_core_flow() {
    let source = r#"export default function (pi) {
	pi.registerProvider("server-2", { oauth: { builtin: "server", name: "Server #2" }, models: [] });
}
"#;
    let flow = Arc::new(ServerLogin::default());
    let lookup = flow.clone();
    let oauth: OAuthLookup = Arc::new(move |id: &str| (id == "server").then(|| lookup.clone() as Arc<dyn OAuthAuth>));
    let h = harness(Setup {
        files: vec![("accounts.ts", source.into())],
        load: vec!["accounts.ts"],
        oauth: Some(oauth),
        ..Setup::default()
    })
    .await;
    let credential = OAuthCredential {
        refresh: "r".into(),
        access: "token".into(),
        expires: pi_ai::now_ms() + 3_600_000,
        extra: Default::default(),
    };
    let stored = Credential::OAuth(credential);
    h.credentials.update("server-2", Box::new(move |_| Box::pin(async move { Ok(Some(stored)) }))).await.unwrap();
    let runtime = h.session.model_runtime().clone();
    assert_eq!(runtime.api_key_for("server-2").await.as_deref(), Some("async-token"));

    let failed = runtime.logout("server-2").await.unwrap_err();
    assert_eq!(failed.to_string(), "account server offline");
    assert!(runtime.is_using_oauth("server-2").await, "a failed server logout keeps the credential");
    runtime.logout("server-2").await.unwrap();
    assert!(!runtime.is_using_oauth("server-2").await);
    assert_eq!(flow.logouts.load(Ordering::SeqCst), 2);
    assert_eq!(h.errors(), Vec::<String>::new());
}
