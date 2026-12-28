use quesadilla::app::command_registration::CommandRegistration;
use quesadilla::config::{AppConfig, EnvironmentValues};
use quesadilla::error::QuesadillaError;

#[test]
fn parses_default_global_configuration() {
    let config = AppConfig::parse(valid_input()).expect("valid configuration");

    assert_eq!(config.base_url.as_str(), "https://matador.chat/");
    assert_eq!(config.command_registration, CommandRegistration::default());
    assert!(config.gateway_shard.is_none());
}

#[test]
fn permission_masks_are_unsigned_and_never_fall_back_on_bad_input() {
    for value in ["", " 1", "+1", "0x1", "-1", "18446744073709551616"] {
        let input = EnvironmentValues {
            showcase_needs: Some(value),
            ..valid_input()
        };
        assert_invalid_variable(
            AppConfig::parse(input).unwrap_err(),
            "MATADOR_SHOWCASE_NEEDS",
        );
    }
    let input = EnvironmentValues {
        showcase_needs: Some("18446744073709551615"),
        ..valid_input()
    };
    assert_eq!(
        AppConfig::parse(input).unwrap().showcase_needs.bits(),
        u64::MAX
    );
}

#[test]
fn parses_command_server_registration() {
    let mut input = valid_input();
    input.command_server_id = Some("123456789012345678");
    let config = AppConfig::parse(input).expect("valid configuration");

    assert_eq!(
        config
            .command_registration
            .server_id()
            .expect("server id present")
            .as_str(),
        "123456789012345678"
    );
}

#[test]
fn parses_global_prune_opt_in() {
    let mut input = valid_input();
    input.delete_server_scoped_commands = Some("true");
    let config = AppConfig::parse(input).expect("valid configuration");

    assert_eq!(
        config.command_registration,
        CommandRegistration::Global {
            prune_server_scoped_commands: true
        }
    );
}

#[test]
fn rejects_prune_opt_in_with_server_registration() {
    let mut input = valid_input();
    input.command_server_id = Some("123");
    input.delete_server_scoped_commands = Some("true");
    let error = AppConfig::parse(input).expect_err("conflicting configuration is invalid");

    assert_invalid_variable(error, "MATADOR_DELETE_SERVER_SCOPED_COMMANDS");
}

#[test]
fn rejects_non_boolean_prune_values() {
    let mut input = valid_input();
    input.delete_server_scoped_commands = Some("yes");
    let error = AppConfig::parse(input).expect_err("boolean spelling is strict");

    assert_invalid_variable(error, "MATADOR_DELETE_SERVER_SCOPED_COMMANDS");
}

#[test]
fn rejects_empty_or_padded_new_configuration_values() {
    for (field, value) in [
        ("command_server_id", ""),
        ("command_server_id", " 123"),
        ("delete_server_scoped_commands", ""),
        ("delete_server_scoped_commands", " true"),
        ("gateway_shard", ""),
        ("gateway_shard", " 0,4"),
    ] {
        assert!(AppConfig::parse(input_with_value(field, value)).is_err());
    }
}

#[test]
fn parses_gateway_shard() {
    let mut input = valid_input();
    input.gateway_shard = Some("0,4");
    let config = AppConfig::parse(input).expect("valid shard configuration");
    let shard = config.gateway_shard.expect("shard present");

    assert_eq!(shard.index(), 0);
    assert_eq!(shard.count(), 4);
}

#[test]
fn rejects_malformed_gateway_shards() {
    for shard in [
        "0", "zero,4", "0,zero", "4,4", "0,0", "0,1,2", "+0,4", "0,+4",
    ] {
        let mut input = valid_input();
        input.gateway_shard = Some(shard);
        let error = AppConfig::parse(input).expect_err("malformed shard is invalid");

        assert_invalid_variable(error, "MATADOR_GATEWAY_SHARD");
    }
}

#[test]
fn rejects_padded_tokens_and_ambiguous_origins() {
    for token in [
        " padded",
        "padded\n",
        "replace-with-the-bot-token-from-the-developer-portal",
    ] {
        let input = EnvironmentValues {
            token: Some(token),
            ..valid_input()
        };
        assert_invalid_variable(AppConfig::parse(input).unwrap_err(), "MATADOR_TOKEN");
    }
    for url in ["", " https://matador.chat", "https://mata\tdor.chat"] {
        let input = EnvironmentValues {
            base_url: Some(url),
            ..valid_input()
        };
        assert_invalid_variable(AppConfig::parse(input).unwrap_err(), "MATADOR_URL");
    }
}

#[test]
fn accepts_ipv6_loopback_for_contract_tests() {
    let input = EnvironmentValues {
        base_url: Some("http://[::1]:9000"),
        ..valid_input()
    };
    assert!(AppConfig::parse(input).is_ok());
}

#[test]
fn rejects_removed_test_server_variable() {
    let mut input = valid_input();
    input.test_server_id = Some("123");
    let error = AppConfig::parse(input).expect_err("removed variable is explicit");

    assert_invalid_variable(error, "MATADOR_TEST_SERVER_ID");
}

#[test]
fn rejects_missing_token() {
    let error = AppConfig::parse(EnvironmentValues::default()).expect_err("token is required");

    assert!(matches!(
        error,
        QuesadillaError::MissingEnvironmentVariable {
            name: "MATADOR_TOKEN"
        }
    ));
}

#[test]
fn rejects_token_with_whitespace() {
    let mut input = valid_input();
    input.token = Some("not valid");
    let error = AppConfig::parse(input).expect_err("token is invalid");

    assert_invalid_variable(error, "MATADOR_TOKEN");
}

#[test]
fn rejects_non_numeric_command_server_id() {
    let mut input = valid_input();
    input.command_server_id = Some("server-one");
    let error = AppConfig::parse(input).expect_err("server id is invalid");

    assert_invalid_variable(error, "MATADOR_COMMAND_SERVER_ID");
}

#[test]
fn rejects_url_with_a_path() {
    let mut input = valid_input();
    input.base_url = Some("https://matador.chat/api");
    let error = AppConfig::parse(input).expect_err("URL is invalid");

    assert_invalid_variable(error, "MATADOR_URL");
}

#[test]
fn rejects_plain_http_outside_loopback() {
    let mut input = valid_input();
    input.base_url = Some("http://matador.chat");
    let error = AppConfig::parse(input).expect_err("plain remote HTTP is invalid");

    assert_invalid_variable(error, "MATADOR_URL");
}

#[test]
fn rejects_url_credentials() {
    let mut input = valid_input();
    input.base_url = Some("https://user:password@matador.chat");
    let error = AppConfig::parse(input).expect_err("URL credentials are invalid");

    assert_invalid_variable(error, "MATADOR_URL");
}

#[test]
fn accepts_plain_http_on_loopback_for_contract_tests() {
    let mut input = valid_input();
    input.base_url = Some("http://127.0.0.1:9000");
    let config = AppConfig::parse(input).expect("loopback HTTP is valid");

    assert_eq!(config.base_url.as_str(), "http://127.0.0.1:9000/");
}

#[test]
fn rejects_urls_with_query_or_fragment() {
    for base_url in [
        "https://matador.chat/?probe=yes",
        "https://matador.chat/#fragment",
    ] {
        let mut input = valid_input();
        input.base_url = Some(base_url);

        assert!(AppConfig::parse(input).is_err());
    }
}

#[test]
fn rejects_non_http_url_schemes() {
    let mut input = valid_input();
    input.base_url = Some("ftp://matador.chat");
    let error = AppConfig::parse(input).expect_err("non-HTTP scheme is invalid");

    assert_invalid_variable(error, "MATADOR_URL");
}

fn input_with_value<'a>(field: &str, value: &'a str) -> EnvironmentValues<'a> {
    let mut input = valid_input();
    match field {
        "command_server_id" => input.command_server_id = Some(value),
        "delete_server_scoped_commands" => input.delete_server_scoped_commands = Some(value),
        "gateway_shard" => input.gateway_shard = Some(value),
        unknown => panic!("unknown configuration field {unknown}"),
    }
    input
}

fn valid_input<'a>() -> EnvironmentValues<'a> {
    EnvironmentValues {
        token: Some("mb_test-token"),
        ..Default::default()
    }
}

fn assert_invalid_variable(error: QuesadillaError, expected: &'static str) {
    let QuesadillaError::InvalidConfiguration { name, .. } = error else {
        panic!("expected an invalid configuration error");
    };
    assert_eq!(name, expected);
}
