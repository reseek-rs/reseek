use reseek::testing::app;
use reseek::testing::issuer::{CLIENT_ID, Issuer};
use reseek_auth::oidc::{DISCOVERY_AGE, Providers, RETRY};

#[tokio::test]
async fn metadata_stale_document_is_used_while_the_provider_is_down() {
  let issuer = Issuer::start().await;
  let config = format!(
    "[web.authentication.oidc.test]\nissuer = \"{}\"\nclient_id = \"{CLIENT_ID}\"\n",
    issuer.url
  );
  let app = app(&config, &[]).await;
  // providers of their own, apart from the daemon's discovery at startup
  let providers = Providers::default();
  let provider = providers
    .get("test", &app.state.config)
    .await
    .unwrap()
    .unwrap();
  provider.metadata().await.unwrap();
  drop(issuer);
  tokio::time::pause();
  tokio::time::advance(DISCOVERY_AGE).await;
  // the read fails, and the day-old document is used
  provider.metadata().await.unwrap();
  // and goes on being used while the provider is not tried again
  provider.metadata().await.unwrap();
  tokio::time::advance(RETRY).await;
  provider.metadata().await.unwrap();
}
