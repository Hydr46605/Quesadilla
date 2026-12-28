use quesadilla::config::AppConfig;
use quesadilla::error::QuesadillaError;

#[test]
fn parses_default_configuration() {
    let config = AppConfig::parse(Some("mb_test-token"), None, None).expect("valid configuration");

    assert_eq!(config.base_url.as_str(), "https://matador.chat/");
    assert!(config.test_server_id.is_none());
}

#[test]
fn parses_test_server_id() {
    let config = AppConfig::parse(Some("mb_test-token"), None, Some("123456789012345678"))
        .expect("valid configuration");

    assert_eq!(
        config.test_server_id.expect("server id present").as_str(),
        "123456789012345678"
    );
}

#[test]
fn rejects_missing_token() {
    let error = AppConfig::parse(None, None, None).expect_err("token is required");

    assert!(matches!(
        error,
        QuesadillaError::MissingEnvironmentVariable {
            name: "MATADOR_TOKEN"
        }
    ));
}

#[test]
fn rejects_token_with_whitespace() {
    let error = AppConfig::parse(Some("not valid"), None, None).expect_err("token is invalid");

    assert!(matches!(
        error,
        QuesadillaError::InvalidConfiguration {
            name: "MATADOR_TOKEN",
            ..
        }
    ));
}

#[test]
fn rejects_url_with_a_path() {
    let error = AppConfig::parse(
        Some("mb_test-token"),
        Some("https://matador.chat/api"),
        None,
    )
    .expect_err("URL is invalid");

    assert!(matches!(
        error,
        QuesadillaError::InvalidConfiguration {
            name: "MATADOR_URL",
            ..
        }
    ));
}

#[test]
fn rejects_plain_http_outside_loopback() {
    let error = AppConfig::parse(Some("mb_test-token"), Some("http://matador.chat"), None)
        .expect_err("plain remote HTTP is invalid");

    assert!(matches!(
        error,
        QuesadillaError::InvalidConfiguration {
            name: "MATADOR_URL",
            ..
        }
    ));
}

#[test]
fn rejects_url_credentials() {
    let error = AppConfig::parse(
        Some("mb_test-token"),
        Some("https://user:password@matador.chat"),
        None,
    )
    .expect_err("URL credentials are invalid");

    assert!(matches!(
        error,
        QuesadillaError::InvalidConfiguration {
            name: "MATADOR_URL",
            ..
        }
    ));
}

#[test]
fn accepts_plain_http_on_loopback_for_contract_tests() {
    let config = AppConfig::parse(Some("mb_test-token"), Some("http://127.0.0.1:9000"), None)
        .expect("loopback HTTP is valid");

    assert_eq!(config.base_url.as_str(), "http://127.0.0.1:9000/");
}

#[test]
fn rejects_non_numeric_test_server_id() {
    let error = AppConfig::parse(Some("mb_test-token"), None, Some("server-one"))
        .expect_err("server id is invalid");

    assert!(matches!(
        error,
        QuesadillaError::InvalidConfiguration {
            name: "MATADOR_TEST_SERVER_ID",
            ..
        }
    ));
}

#[test]
fn rejects_urls_with_query_or_fragment() {
    let query = AppConfig::parse(
        Some("mb_test-token"),
        Some("https://matador.chat/?probe=yes"),
        None,
    );
    let fragment = AppConfig::parse(
        Some("mb_test-token"),
        Some("https://matador.chat/#fragment"),
        None,
    );

    assert!(query.is_err());
    assert!(fragment.is_err());
}

#[test]
fn rejects_non_http_url_schemes() {
    let error = AppConfig::parse(Some("mb_test-token"), Some("ftp://matador.chat"), None)
        .expect_err("non-HTTP scheme is invalid");

    assert!(matches!(
        error,
        QuesadillaError::InvalidConfiguration {
            name: "MATADOR_URL",
            ..
        }
    ));
}
