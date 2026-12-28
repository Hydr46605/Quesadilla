use std::process::{Command, Output};

use quesadilla::app::commands;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn binary() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_quesadilla"));
    command.current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests"));
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("MATADOR_")
        {
            command.env_remove(key);
        }
    }
    command
}

fn output_text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn offline_commands_match_the_registration_payload_without_credentials() {
    let output = binary().arg("--commands").output().unwrap();
    assert!(output.status.success());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
        serde_json::to_value(
            commands::router(Default::default(), Default::default())
                .unwrap()
                .commands()
        )
        .unwrap()
    );
}

#[test]
fn preview_applies_the_operator_mask_without_a_token() {
    let output = binary()
        .arg("--commands")
        .env("MATADOR_SHOWCASE_NEEDS", "1024")
        .output()
        .unwrap();
    assert!(output.status.success());
    let commands: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
    let showcase = commands
        .iter()
        .find(|cmd| cmd["name"] == "showcase")
        .unwrap();
    assert_eq!(showcase["needs"], "1024");
}

#[test]
fn announcement_registration_is_opt_in_without_leaking_ids() {
    let default = binary().arg("--commands").output().unwrap();
    assert!(default.status.success());
    assert!(!output_text(&default).contains("\"announce\""));
    for flag in ["--commands", "--check"] {
        let output = binary()
            .arg(flag)
            .env("MATADOR_TOKEN", "local-marker")
            .env("MATADOR_ANNOUNCERS", "123456:987654")
            .output()
            .unwrap();
        assert!(output.status.success());
        let text = output_text(&output);
        assert!(text.contains("announce"));
        assert!(!text.contains("123456") && !text.contains("987654"));
        let invalid = binary()
            .arg(flag)
            .env("MATADOR_TOKEN", "local-marker")
            .env("MATADOR_ANNOUNCERS", "private-marker")
            .output()
            .unwrap();
        assert!(!invalid.status.success());
        assert!(output_text(&invalid).contains("MATADOR_ANNOUNCERS"));
        assert!(!output_text(&invalid).contains("private-marker"));
    }
}

#[test]
fn help_and_version_do_not_require_configuration() {
    for (flag, expected) in [("-h", "--check"), ("--version", env!("CARGO_PKG_VERSION"))] {
        let output = binary().arg(flag).output().unwrap();
        assert!(output.status.success());
        assert!(output_text(&output).contains(expected));
    }
}

#[test]
fn check_does_not_inherit_a_parent_dotenv() {
    let output = binary().arg("--check").output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output_text(&output).contains("MATADOR_TOKEN"));
}

#[test]
fn check_describes_destructive_startup_without_connecting() {
    let output = binary()
        .arg("--check")
        .env("MATADOR_TOKEN", "local-marker")
        .env("MATADOR_URL", "http://127.0.0.1:1")
        .env("MATADOR_DELETE_SERVER_SCOPED_COMMANDS", "true")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(output_text(&output).contains("WARNING"));
    assert!(!output_text(&output).contains("local-marker"));
}

#[test]
fn probe_refuses_custom_origins_before_sending_credentials() {
    let output = binary()
        .arg("--probe")
        .env("MATADOR_URL", "http://127.0.0.1:1")
        .env("MATADOR_TOKEN", "local-marker")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output_text(&output).contains("--probe requires https://matador.chat"));
    assert!(!output_text(&output).contains("local-marker"));
}

#[tokio::test]
async fn listen_connects_to_the_shard_without_registration_or_pruning() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/gateway"))
        .and(query_param("shard", "1,4"))
        .and(header("authorization", "Bot local-marker"))
        .respond_with(ResponseTemplate::new(403).set_body_string("private-marker"))
        .expect(1)
        .mount(&server)
        .await;
    let origin = server.uri();
    let output = tokio::task::spawn_blocking(move || {
        binary()
            .arg("--listen")
            .env("MATADOR_URL", origin)
            .env("MATADOR_TOKEN", "local-marker")
            .env("MATADOR_GATEWAY_SHARD", "1,4")
            .env("MATADOR_DELETE_SERVER_SCOPED_COMMANDS", "true")
            .env("RUST_LOG", "trace")
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output_text(&output).contains("403"));
    assert!(!output_text(&output).contains("marker"));
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[test]
fn invalid_arguments_never_start_the_bot_or_echo_values() {
    for args in [
        vec!["marker"],
        vec!["--check", "marker"],
        vec!["--listen", "--check"],
    ] {
        let output = binary().args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(!output_text(&output).contains("marker"));
    }
}
