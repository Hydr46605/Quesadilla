use super::*;

fn snapshot() -> Value {
    json!({"id":"10","owner_id":"20",
        "channels":[{"id":"30","name":"lobby","kind":"text","overwrites":[]},
            {"id":"31","name":"music","kind":"voice","overwrites":[]},
            {"id":"32","name":"staff","kind":"text","overwrites":[{"target":"13","member":false,"allow":"1024","deny":"0"}]}],
        "roles":[{"id":"10","name":"@everyone","permissions":"0","position":0},
            {"id":"11","name":"Newcomer","permissions":"1024","position":1},
            {"id":"12","name":"Books","permissions":"0","position":2},
            {"id":"13","name":"Hidden","permissions":"0","position":3},
            {"id":"14","name":"Admin","permissions":"1","position":4}],
        "members":[{"user":{"id":"42","bot":false},"roles":[]},{"user":{"id":"20","bot":false},"roles":[]}]
    })
}

async fn start(listener: &TcpListener) -> TestSocket {
    let mut socket = accept_async(listener.accept().await.unwrap().0)
        .await
        .unwrap();
    socket
        .send(Message::text(
            json!({"t":"READY","d":{"me":{"id":"77"},"servers":[snapshot()]}}).to_string(),
        ))
        .await
        .unwrap();
    socket
}

async fn action(
    http: &MockServer,
    socket: &mut TestSocket,
    id: &str,
    name: &str,
    person: &str,
    choice: Option<&str>,
    title: &str,
) {
    let kind = if choice.is_some() {
        "menu"
    } else if name.contains(':') {
        "button"
    } else {
        "command"
    };
    let mut event = announcement(id, kind, name);
    event["permissions"] = json!(if person == "20" && id != "7" {
        "1"
    } else {
        "0"
    });
    event["person"] = json!({"id":person});
    if let Some(value) = choice {
        event["values"] = json!([value]);
    }
    exchange(http, socket, (event, json!({"private":true}))).await;
    let requests = http.received_requests().await.unwrap();
    let payload = requests
        .iter()
        .find(|r| r.url.path() == format!("/api/v1/interactions/{id}/fixture"))
        .unwrap()
        .body_json::<Value>()
        .unwrap();
    assert_eq!(
        payload["cards"][0]["title"], title,
        "interaction {id}: {payload}"
    );
}

#[tokio::test]
async fn roles_require_current_evidence_and_join_does_not_depend_on_greetings() {
    let http = MockServer::start().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let file = format!(
        "roles-{}-{}.sqlite3",
        std::process::id(),
        listener.local_addr().unwrap().port()
    );
    let url = format!("sqlite://{file}?mode=rwc");
    let automatic = Mock::given(method("PUT"))
        .and(path("/api/v1/servers/10/members/43/roles/11"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount_as_scoped(&http)
        .await;
    for verb in ["PUT", "DELETE"] {
        Mock::given(method(verb))
            .and(path("/api/v1/servers/10/members/42/roles/12"))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&http)
            .await;
    }
    let run = async {
        let mut socket = start(&listener).await;
        for (id, name, person, choice, title) in [
            (
                "1",
                "roles:pick:join:0",
                "20",
                Some("14"),
                "Choose another role",
            ),
            (
                "2",
                "roles:pick:join:0",
                "20",
                Some("13"),
                "Choose another role",
            ),
            (
                "3",
                "roles:pick:join:0",
                "20",
                Some("10"),
                "Choose another role",
            ),
            ("4", "roles:pick:join:0", "20", Some("11"), "Assign on join"),
            ("5", "roles:apply:4", "42", None, "Refresh required"),
            ("6", "roles:apply:4", "20", None, "Server roles"),
            (
                "7",
                "roles:pick:optional:1",
                "20",
                Some("12"),
                "Access unavailable",
            ),
            (
                "8",
                "roles:pick:optional:1",
                "20",
                Some("12"),
                "Offer in /roles",
            ),
            ("9", "roles:apply:8", "20", None, "Server roles"),
            ("10", "roles:me:2:12", "42", None, "Add role"),
            ("11", "roles:apply:10", "42", None, "Confirmed by Matador"),
            ("12", "roles:apply:10", "42", None, "Refresh required"),
        ] {
            action(&http, &mut socket, id, name, person, choice, title).await;
        }
        socket.send(Message::text(json!({"t":"MEMBER_UPDATE","d":{"server_id":"10","member":{"user":{"id":"42","bot":false},"roles":["12"]}}}).to_string())).await.unwrap();
        action(
            &http,
            &mut socket,
            "13",
            "roles:me:2:12",
            "42",
            None,
            "Leave role",
        )
        .await;
        action(
            &http,
            &mut socket,
            "14",
            "roles:apply:13",
            "42",
            None,
            "Confirmed by Matador",
        )
        .await;
        for (id, bot, roles) in [
            ("44", Some(true), json!([])),
            ("45", None, json!([])),
            ("46", Some(false), json!(["11"])),
            ("43", Some(false), json!([])),
            ("43", Some(false), json!([])),
        ] {
            socket.send(Message::text(json!({"t":"MEMBER_JOIN","d":{"server_id":"10","member":{"user":{"id":id,"bot":bot},"roles":roles}}}).to_string())).await.unwrap();
        }
        automatic.wait_until_satisfied().await;
        action(
            &http,
            &mut socket,
            "15",
            "roles:log",
            "20",
            None,
            "Recent role changes",
        )
        .await;
        action(
            &http,
            &mut socket,
            "16",
            "roles:me:2:12",
            "42",
            None,
            "Leave role",
        )
        .await;
        let mut changed = snapshot();
        changed["roles"][2]["permissions"] = json!("1");
        socket
            .send(Message::text(
                json!({"t":"SERVER_UPDATE","d":changed}).to_string(),
            ))
            .await
            .unwrap();
        action(
            &http,
            &mut socket,
            "17",
            "roles:apply:16",
            "42",
            None,
            "Skipped: check role and member details",
        )
        .await;
        Ok(())
    };
    timeout(
        Duration::from_secs(15),
        run_with_settings(&http, &listener, None, run, Some(("10:20", &url))),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(http.received_requests().await.unwrap().len(), 20);
    remove_fixture(&file).await;
}

#[tokio::test]
async fn backup_restore_creates_only_missing_public_resources_after_review() {
    let http = MockServer::start().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let file = format!(
        "backup-{}-{}.sqlite3",
        std::process::id(),
        listener.local_addr().unwrap().port()
    );
    let url = format!("sqlite://{file}?mode=rwc");
    for (part, body, id) in [
        ("channels", json!({"kind":"voice","name":"music"}), "51"),
        ("roles", json!({"name":"Admin","permissions":"0"}), "52"),
    ] {
        Mock::given(method("POST"))
            .and(path(format!("/api/v1/servers/10/{part}")))
            .and(wiremock::matchers::body_json(body))
            .respond_with(ResponseTemplate::new(201).set_body_json(json!({"id":id})))
            .expect(1)
            .mount(&http)
            .await;
    }
    let run = async {
        let mut socket = start(&listener).await;
        action(&http, &mut socket, "1", "backup", "42", None, "Owner only").await;
        action(
            &http,
            &mut socket,
            "2",
            "layout:save",
            "20",
            None,
            "Save layout?",
        )
        .await;
        action(
            &http,
            &mut socket,
            "3",
            "layout:apply:2",
            "20",
            None,
            "Templates & backups",
        )
        .await;
        let mut changed = snapshot();
        changed["channels"].as_array_mut().unwrap().truncate(1);
        changed["roles"].as_array_mut().unwrap().pop();
        socket
            .send(Message::text(
                json!({"t":"SERVER_UPDATE","d":changed}).to_string(),
            ))
            .await
            .unwrap();
        for (id, name, title) in [
            ("4", "layout:restore:3", "Review: 2 / 2"),
            ("5", "layout:omit:4:0", "Review: 1 / 1"),
            ("6", "layout:apply:4", "Refresh required"),
            ("60", "layout:cancel:5", "Templates & backups"),
            ("61", "layout:apply:5", "Refresh required"),
            ("7", "layout:restore:3", "Owner only"),
            ("8", "layout:restore:3", "Review: 2 / 2"),
            ("9", "layout:apply:8", "Nothing left to create"),
            ("10", "layout:apply:8", "Refresh required"),
            ("11", "layout:restore:3", "Nothing left to create"),
        ] {
            action(&http, &mut socket, id, name, "20", None, title).await;
        }
        Ok(())
    };
    timeout(
        Duration::from_secs(12),
        run_with_settings(&http, &listener, None, run, Some(("10:20", &url))),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(http.received_requests().await.unwrap().len(), 15);
    remove_fixture(&file).await;
}
