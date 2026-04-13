use h2_assist::config::AppConfig;
use h2_assist::http::{ApiClient, ChatRequest};
use httpmock::Method::POST;
use httpmock::{Method::GET, MockServer};

#[tokio::test]
async fn health_check_ok() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET).path("/health");
        then.status(200).body("{\"status\":\"ok\"}");
    });

    let cfg = AppConfig {
        llm_endpoint: server.base_url(),
        request_timeout_secs: 5,
    };
    let client = ApiClient::new(&cfg).unwrap();
    client.health_check().await.unwrap();
}

#[tokio::test]
async fn chat_roundtrip() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(POST).path("/api/v1/chat");
        then.status(200)
            .header("content-type", "application/json")
            .body("{\"reply\":\"hello\",\"session_id\":\"abc\",\"sources\":[]}");
    });

    let cfg = AppConfig {
        llm_endpoint: server.base_url(),
        request_timeout_secs: 5,
    };
    let client = ApiClient::new(&cfg).unwrap();
    let req = ChatRequest {
        session_id: None,
        user_input: "hi",
        mode: "chat",
    };
    let resp = client.chat(&req).await.unwrap();
    assert_eq!(resp.reply, "hello");
    assert_eq!(resp.session_id.as_deref(), Some("abc"));
}
