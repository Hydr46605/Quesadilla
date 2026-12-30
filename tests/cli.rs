use std::process::{Command, Output};

use quesadilla::app::commands;
use wiremock::matchers::{body_json, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn operator_backup_is_private_consistent_and_never_overwrites_a_directory() {
    use sqlx::ConnectOptions;
    use sqlx::sqlite::SqliteConnectOptions;
    let root = std::env::temp_dir().join(format!("quesadilla-copy-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let source = root.join("source.sqlite3");
    let mut db = SqliteConnectOptions::new()
        .filename(&source)
        .create_if_missing(true)
        .connect()
        .await
        .unwrap();
    sqlx::migrate!("./migrations").run(&mut db).await.unwrap();
    sqlx::query("INSERT INTO server_language VALUES ('10','it')")
        .execute(&mut db)
        .await
        .unwrap();
    let mut copy = binary();
    copy.current_dir(&root)
        .env("MATADOR_CONFIG_ADMINS", "10:20")
        .env(
            "QUESADILLA_DATABASE_URL",
            "sqlite://source.sqlite3?mode=rwc",
        )
        .args(["--backup-sqlite", "snapshot"]);
    assert!(copy.output().unwrap().status.success());
    sqlx::query("UPDATE server_language SET language='en'")
        .execute(&mut db)
        .await
        .unwrap();
    assert!(!copy.output().unwrap().status.success());
    let path = root.join("snapshot/quesadilla.sqlite3");
    let mut stored = SqliteConnectOptions::new()
        .filename(&path)
        .read_only(true)
        .connect()
        .await
        .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT language FROM server_language")
            .fetch_one(&mut stored)
            .await
            .unwrap(),
        "it"
    );
    sqlx::Connection::close(stored).await.unwrap();
    sqlx::Connection::close(db).await.unwrap();
    std::fs::remove_file(path).unwrap();
    std::fs::remove_file(source).unwrap();
    std::fs::remove_dir(root.join("snapshot")).unwrap();
    std::fs::remove_dir(root).unwrap();
}

fn binary() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_quesadilla"));
    command.env_remove("QUESADILLA_DATABASE_URL");
    command.env_remove("LASTFM_API_KEY");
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
        serde_json::to_value(quesadilla::app::greetings::catalog(
            &commands::router(Default::default(), Default::default()).unwrap(),
            false
        ))
        .unwrap()
    );
}

#[test]
fn command_pictures_do_not_require_server_admins_or_accept_urls() {
    let check = |key: &str| {
        binary()
            .arg("--check")
            .env("MATADOR_TOKEN", "fixture")
            .env("MATADOR_HELP_PICTURE", key)
            .env("MATADOR_PING_PICTURE", "ping-art")
            .output()
            .unwrap()
    };
    assert!(check("help-art").status.success());
    assert!(!check("https://example.org/help.png").status.success());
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn profile_changes_are_explicit_single_field_and_verified() {
    for (flag, field, value) in [
        ("--set-avatar", "avatar", "u-sprite"),
        ("--set-banner", "banner", "u-moon"),
        ("--set-status", "status", "Hosted on Altare.gg!"),
    ] {
        let server = MockServer::start().await;
        let apply = || {
            binary()
                .args([flag, value])
                .env("MATADOR_TOKEN", "fixture")
                .env("MATADOR_URL", server.uri())
                .output()
                .unwrap()
        };
        let before = Mock::given(method("GET"))
            .and(path("/api/v1/me"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"id":"8"})))
            .expect(2)
            .mount_as_scoped(&server)
            .await;
        Mock::given(method("PATCH"))
            .and(path("/api/v1/me"))
            .and(body_json(serde_json::json!({(field):value})))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;
        let unconfirmed = apply();
        assert!(!unconfirmed.status.success());
        assert!(output_text(&unconfirmed).contains("not confirmed"));
        drop(before);
        Mock::given(method("GET"))
            .and(path("/api/v1/me"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"id":"8",(field):value})),
            )
            .expect(1)
            .mount(&server)
            .await;
        assert!(apply().status.success());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn explicitly_installing_art_resumes_after_failure_without_editing_the_bot() {
    let server = MockServer::start().await;
    let dir = std::env::temp_dir().join(format!(
        "quesadilla-art-{}-{}",
        std::process::id(),
        server.address().port()
    ));
    std::fs::create_dir(&dir).unwrap();
    let upload = || {
        let mut cmd = binary();
        cmd.current_dir(&dir)
            .arg("--upload-art")
            .env("MATADOR_TOKEN", "fixture")
            .env("MATADOR_URL", server.uri());
        cmd.output().unwrap()
    };
    let mut names = Vec::new();
    for (scene, key) in [
        ("help", "HELP"),
        ("ping", "PING"),
        ("welcome", "WELCOME"),
        ("goodbye", "GOODBYE"),
        ("icons", "ICONS"),
        ("setup", "SETUP"),
        ("tea", "TEA"),
        ("home", "HOME"),
        ("channel", "CHANNEL"),
        ("settings", "SETTINGS"),
        ("tools", "TOOLS"),
        ("ticket", "TICKET"),
        ("roles", "ROLES"),
        ("moderation", "MODERATION"),
        ("faq", "FAQ"),
        ("arrival", "ARRIVAL"),
        ("guard", "GUARD"),
        ("backup", "BACKUP"),
        ("verified", "VERIFIED"),
        ("ticket-open", "TICKET_OPEN"),
        ("ticket-desk", "TICKET_DESK"),
        ("ticket-closed", "TICKET_CLOSED"),
        ("ticket-archive", "TICKET_ARCHIVE"),
    ] {
        let ext = if scene == "icons" { "png" } else { "gif" };
        let image = std::fs::read(format!("assets/brand/{scene}.{ext}")).unwrap();
        let name = format!("u-{scene}");
        let suffix = if scene == "icons" { "_V3" } else { "" };
        let key_file = dir
            .join(".quesadilla-art")
            .join(format!("MATADOR_{key}_PICTURE{suffix}"));
        if scene == "ping" {
            let unavailable = Mock::given(method("POST"))
                .and(path("/api/v1/media"))
                .and(wiremock::matchers::body_bytes(image.clone()))
                .respond_with(ResponseTemplate::new(503))
                .expect(1)
                .mount_as_scoped(&server)
                .await;
            assert!(!upload().status.success());
            assert!(!key_file.exists());
            drop(unavailable);
        }
        Mock::given(method("POST"))
            .and(path("/api/v1/media"))
            .and(header("content-type", format!("image/{ext}")))
            .and(wiremock::matchers::body_bytes(image))
            .respond_with(ResponseTemplate::new(201).set_body_json(&name))
            .expect(1)
            .mount(&server)
            .await;
        names.push((key_file, name));
    }
    assert!(upload().status.success());
    assert!(upload().status.success());
    assert_eq!(
        server.received_requests().await.unwrap().len(),
        names.len() + 1
    );
    for (file, expected) in names {
        assert_eq!(std::fs::read_to_string(&file).unwrap(), expected);
        std::fs::remove_file(file).unwrap();
    }
    std::fs::remove_dir(dir.join(".quesadilla-art")).unwrap();
    std::fs::remove_dir(dir).unwrap();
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
fn check_identifies_the_only_mode_that_can_change_the_catalog() {
    let output = binary()
        .arg("--check")
        .env("MATADOR_TOKEN", "local-marker")
        .env("MATADOR_URL", "http://127.0.0.1:1")
        .env("MATADOR_DELETE_SERVER_SCOPED_COMMANDS", "true")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(output_text(&output).contains("WARNING"));
    assert!(output_text(&output).contains("Only --register changes the catalog"));
    assert!(!output_text(&output).contains("local-marker"));
}

#[test]
fn check_reports_runtime_limits_and_rejects_invalid_settings_offline() {
    let check = |options: &[(&str, &str)]| {
        binary()
            .arg("--check")
            .env("MATADOR_TOKEN", "local-marker")
            .envs(options.iter().copied())
            .output()
            .unwrap()
    };
    let defaults = check(&[]);
    assert!(defaults.status.success());
    assert!(output_text(&defaults).contains("8 workers, 64 pending"));
    assert!(output_text(&defaults).contains("Server cache: up to 100000 entries"));
    let custom = check(&[
        ("MATADOR_WORKERS", "64"),
        ("MATADOR_QUEUE_CAPACITY", "1024"),
        ("MATADOR_CACHE_ENTRIES", "100000"),
    ]);
    assert!(custom.status.success());
    assert!(output_text(&custom).contains("64 workers, 1024 pending"));
    assert!(output_text(&custom).contains("100000 entries"));
    for (key, excess) in [
        ("MATADOR_WORKERS", "65"),
        ("MATADOR_QUEUE_CAPACITY", "1025"),
        ("MATADOR_CACHE_ENTRIES", "100001"),
    ] {
        for raw in ["0", "+1", "", " 8", excess, "private-marker"] {
            let output = check(&[(key, raw)]);
            assert!(!output.status.success(), "{key} accepted {raw:?}");
            assert!(output_text(&output).contains(key));
            assert!(!output_text(&output).contains("marker"));
        }
    }
}

#[tokio::test]
async fn register_replaces_the_previewed_catalog_once_without_opening_a_gateway() {
    let server = MockServer::start().await;
    const KEY: &str = "0123456789abcdef0123456789abcdef";
    let preview = binary()
        .arg("--commands")
        .env("LASTFM_API_KEY", KEY)
        .env("MATADOR_ANNOUNCERS", "10:20")
        .env("MATADOR_CONFIG_ADMINS", "10:21")
        .output()
        .unwrap();
    let commands: serde_json::Value = serde_json::from_slice(&preview.stdout).unwrap();
    let definitions = commands.as_array().unwrap();
    let names: std::collections::HashSet<_> = definitions
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(names.len(), definitions.len());
    assert!(!output_text(&preview).contains(KEY));
    for command in ["setup", "config", "flip", "rps", "teams", "lastfm"] {
        assert!(names.contains(command), "missing /{command}");
    }
    Mock::given(method("GET"))
        .and(path("/api/v1/bot"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"id":"8"})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/api/v1/apps/8/commands"))
        .and(query_param("server", "10"))
        .and(body_json(commands))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    let origin = server.uri();
    let output = tokio::task::spawn_blocking(move || {
        binary()
            .arg("--register")
            .env("MATADOR_TOKEN", "local-marker")
            .env("LASTFM_API_KEY", KEY)
            .env("MATADOR_COMMAND_SERVER_ID", "10")
            .env("MATADOR_ANNOUNCERS", "10:20")
            .env("MATADOR_CONFIG_ADMINS", "10:21")
            .env(
                "QUESADILLA_DATABASE_URL",
                "postgres://local:private-marker@127.0.0.1:1/unused",
            )
            .env("MATADOR_URL", origin)
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(output.status.success(), "{}", output_text(&output));
    assert!(!output_text(&output).contains("marker"));
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[test]
fn server_config_is_offline_opt_in_and_never_prints_credentials() {
    let default = binary().arg("--commands").output().unwrap();
    assert!(!output_text(&default).contains("\"config\""));
    assert!(!output_text(&default).contains("\"setup\""));
    assert!(output_text(&default).contains("\"clear\""));
    assert!(!output_text(&default).contains("\"ticket\""));
    for flag in ["--commands", "--check"] {
        let output = binary()
            .arg(flag)
            .env("MATADOR_CONFIG_ADMINS", "100001:222222,100001:333333")
            .env("MATADOR_TOKEN", "marker")
            .env(
                "QUESADILLA_DATABASE_URL",
                "postgres://local:private-marker@127.0.0.1:1/test",
            )
            .output()
            .unwrap();
        assert!(output.status.success());
        let text = output_text(&output);
        assert!(text.contains("config"));
        for secret in ["100001", "222222", "333333", "marker"] {
            assert!(!text.contains(secret));
        }
    }
    for (key, raw) in [
        ("MATADOR_CONFIG_ADMINS", "10:20,10:20"),
        ("MATADOR_CONFIG_ADMINS", "invalid-marker"),
        ("QUESADILLA_DATABASE_URL", "sqlite::memory:"),
        ("QUESADILLA_DATABASE_URL", "https://private-marker"),
        ("MATADOR_WELCOME_PICTURE", "../private-marker"),
        ("MATADOR_GOODBYE_PICTURE", "http://private-marker"),
    ] {
        let output = binary()
            .arg("--check")
            .env("MATADOR_TOKEN", "marker")
            .env("MATADOR_CONFIG_ADMINS", "10:20")
            .env(key, raw)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(output_text(&output).contains(key));
        assert!(!output_text(&output).contains("marker"));
    }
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
    assert_listener_only(&["--listen"]).await;
}

#[tokio::test]
async fn default_startup_is_safe_even_with_global_cleanup_configured() {
    assert_listener_only(&[]).await;
}

async fn assert_listener_only(args: &'static [&'static str]) {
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
            .args(args)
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
    assert!(output_text(&output).contains("interaction totals"));
    assert!(!output_text(&output).contains("marker"));
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[test]
fn invalid_arguments_never_start_the_bot_or_echo_values() {
    for args in [
        vec!["marker"],
        vec!["--check", "marker"],
        vec!["--listen", "--check"],
        vec!["--register", "--listen"],
    ] {
        let output = binary().args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(!output_text(&output).contains("marker"));
    }
}
