use h2_assist::config::AppConfig;

#[test]
fn default_config_has_endpoint() {
    let cfg = AppConfig::default();
    assert!(!cfg.llm_endpoint.is_empty());
    assert!(cfg.request_timeout_secs > 0);
}
