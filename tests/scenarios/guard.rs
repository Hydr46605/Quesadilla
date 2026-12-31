use super::*;

fn snapshot(bits: &str) -> Value {
    json!({"id":"10","owner_id":"20",
        "channels":[{"id":"30","name":"lobby","kind":"text","overwrites":[]}],
        "roles":[{"id":"10","name":"@everyone","position":0,"permissions":bits},
            {"id":"11","name":"Verified","position":1,"permissions":"0"},
            {"id":"12","name":"Staff","position":4,"permissions":"102"},
            {"id":"13","name":"Service","position":5,"permissions":"1"}],
        "members":[{"user":{"id":"20","username":"Boss","bot":false},"roles":[]},
            {"user":{"id":"21","username":"Mod","bot":false},"roles":["12"]},
            {"user":{"id":"42","username":"Mira","bot":false},"roles":[]},
            {"user":{"id":"43","username":"Luis","bot":false},"roles":[]},
            {"user":{"id":"44","username":"Otto","bot":false},"roles":[]},
            {"user":{"id":"77","username":"Service","bot":true},"roles":["13"]}]
    })
}

async fn start(listener: &TcpListener) -> TestSocket {
    let mut socket = accept_async(listener.accept().await.unwrap().0)
        .await
        .unwrap();
    socket
        .send(Message::text(
            json!({"t":"READY","d":{"me":{"id":"77"},"servers":[snapshot("3088"),
        {"id":"11","owner_id":"20","channels":[{"id":"31","kind":"text","name":"other"}]}]}})
            .to_string(),
        ))
        .await
        .unwrap();
    socket
}

fn event(id: u32, name: &str, person: &str, mask: &str) -> Value {
    let mut e = announcement(
        &id.to_string(),
        if name.contains(':') {
            "button"
        } else {
            "command"
        },
        name,
    );
    e["person"] = json!({"id":person});
    e["permissions"] = json!(mask);
    e
}

fn select(id: u32, route: &str, value: &str) -> Value {
    let mut e = event(id, route, "20", "1");
    e["kind"] = json!("menu");
    e["values"] = json!([value]);
    e
}

async fn channels(socket: &mut TestSocket, name: &str) {
    let mut s = snapshot("3088");
    s["channels"].as_array_mut().unwrap().extend([
        json!({"id":"32","kind":"text","name":name,"overwrites":[]}),
        json!({"id":"33","kind":"text","name":"staff","overwrites":[]}),
    ]);
    socket
        .send(Message::text(
            json!({"t":"SERVER_UPDATE","d":s}).to_string(),
        ))
        .await
        .unwrap();
}

async fn gated(socket: &mut TestSocket, count: usize, allow: &str) {
    let mut s = snapshot("3088");
    s["roles"][1]["permissions"] = json!("65536");
    for i in 0..count {
        s["channels"].as_array_mut().unwrap().push(json!({
            "id":(40+i).to_string(), "name":format!("community-{i}"), "kind":"text",
            "overwrites":[
                {"member":false,"target":"10","allow":"0","deny":"1024"},
                {"member":false,"target":"11","allow":allow,"deny":"0"}
            ]
        }));
    }
    socket
        .send(Message::text(
            json!({"t":"SERVER_UPDATE","d":s}).to_string(),
        ))
        .await
        .unwrap();
}

#[tokio::test]
async fn verification_reviews_channel_grants_and_pauses_on_drift_after_restart() {
    let http = MockServer::start().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let file = format!(
        "gate-{}-{}.sqlite3",
        std::process::id(),
        http.address().port()
    );
    assert!(!std::path::Path::new(&file).exists());
    let url = format!("sqlite://{file}?mode=rwc");
    for restart in [false, true] {
        let run = async {
            let mut socket = start(&listener).await;
            gated(&mut socket, 1, "3072").await;
            if restart {
                let settings =
                    answer(&http, &mut socket, event(10, "verify:settings", "20", "1")).await;
                assert_eq!(settings["menus"][0]["id"], "verify:channel:1:0");
                gated(&mut socket, 1, "1024").await;
                let stale =
                    answer(&http, &mut socket, event(11, "verify:begin:1", "42", "0")).await;
                assert!(stale.to_string().contains("Verification paused"));
                let paused =
                    answer(&http, &mut socket, event(12, "verify:settings", "20", "1")).await;
                assert!(paused.to_string().contains("Verification paused"));
                assert_eq!(paused["menus"][0]["id"], "verify:role:1:0");
                let review = answer(&http, &mut socket, select(13, "verify:role:1:0", "11")).await;
                assert!(review.to_string().contains("guard:apply:13"));
                let saved =
                    answer(&http, &mut socket, event(14, "guard:apply:13", "20", "1")).await;
                assert_eq!(saved["menus"][0]["id"], "verify:channel:2:0");
                let old = answer(&http, &mut socket, event(15, "verify:begin:1", "42", "0")).await;
                assert_eq!(old["private"], true);
                assert_eq!(old["buttons"][0]["id"], "verify:begin:2");
                return Ok(());
            }
            let denied = answer(&http, &mut socket, event(1, "verify:guide", "42", "0")).await;
            assert!(!denied.to_string().contains("@everyone"));
            let guide = answer(&http, &mut socket, event(2, "verify:guide", "20", "1")).await;
            assert!(guide.to_string().contains("@everyone"));
            let review = answer(&http, &mut socket, select(3, "verify:role:0:0", "11")).await;
            let text = review.to_string();
            for label in [
                "Read history",
                "#community-0",
                "View channels",
                "Send messages",
                "@everyone",
            ] {
                assert!(text.contains(label), "{review}");
            }
            assert_eq!(review["private"], true);
            gated(&mut socket, 2, "3072").await;
            let changed = answer(&http, &mut socket, event(4, "guard:apply:3", "20", "1")).await;
            assert!(!changed.to_string().contains("Saved"));
            gated(&mut socket, 1, "3072").await;
            answer(&http, &mut socket, select(5, "verify:role:0:0", "11")).await;
            let saved = answer(&http, &mut socket, event(6, "guard:apply:5", "20", "1")).await;
            let channels = saved["menus"][0]["choices"].as_array().unwrap();
            assert_eq!(channels.len(), 1);
            assert_eq!(channels[0]["value"], "30");
            let blocked = answer(&http, &mut socket, select(7, "verify:channel:1:0", "40")).await;
            assert!(!blocked.to_string().contains("guard:apply"));
            let preview = answer(&http, &mut socket, select(8, "verify:channel:1:0", "30")).await;
            assert!(preview.to_string().contains("guard:apply:8"));
            assert!(!preview.to_string().contains("community-0"));
            Ok(())
        };
        timeout(
            Duration::from_secs(15),
            run_with_settings(&http, &listener, None, run, Some(("public", &url))),
        )
        .await
        .unwrap()
        .unwrap();
    }
    remove_fixture(&file).await;
}

#[tokio::test]
async fn verification_never_approves_partial_reviews_or_staff_channel_powers() {
    let http = MockServer::start().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let file = format!(
        "rules-{}-{}.sqlite3",
        std::process::id(),
        http.address().port()
    );
    assert!(!std::path::Path::new(&file).exists());
    let url = format!("sqlite://{file}?mode=rwc");
    let run = async {
        let mut socket = start(&listener).await;
        for (i, allow) in ["1025", "8192", "1099511627776"].into_iter().enumerate() {
            gated(&mut socket, 1, allow).await;
            let rejected = answer(
                &http,
                &mut socket,
                select(i as u32 + 1, "verify:role:0:0", "11"),
            )
            .await;
            assert!(!rejected.to_string().contains("guard:apply"));
        }
        gated(&mut socket, 6, "1024").await;
        let first = answer(&http, &mut socket, select(4, "verify:role:0:0", "11")).await;
        assert!(first.to_string().contains("verify:next:4"));
        assert!(!first.to_string().contains("guard:apply"));
        let skip = answer(&http, &mut socket, event(5, "guard:apply:4", "20", "1")).await;
        assert_eq!(skip["cards"][0]["title"], "Refresh required");
        answer(&http, &mut socket, select(6, "verify:role:0:0", "11")).await;
        let last = answer(&http, &mut socket, event(7, "verify:next:6", "20", "1")).await;
        assert!(last.to_string().contains("community-5"));
        assert!(last.to_string().contains("guard:apply:7"));
        let mut missing = snapshot("3088");
        missing["channels"][0]
            .as_object_mut()
            .unwrap()
            .remove("overwrites");
        socket
            .send(Message::text(
                json!({"t":"SERVER_UPDATE","d":missing}).to_string(),
            ))
            .await
            .unwrap();
        let unknown = answer(&http, &mut socket, select(8, "verify:role:0:0", "11")).await;
        assert!(!unknown.to_string().contains("guard:apply"));
        Ok(())
    };
    timeout(
        Duration::from_secs(15),
        run_with_settings(&http, &listener, None, run, Some(("public", &url))),
    )
    .await
    .unwrap()
    .unwrap();
    remove_fixture(&file).await;
}

#[tokio::test]
async fn verification_menu_previews_then_publishes_only_to_the_confirmed_channel() {
    let http = MockServer::start().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let file = format!(
        "destination-{}-{}.sqlite3",
        std::process::id(),
        http.address().port()
    );
    assert!(!std::path::Path::new(&file).exists());
    let url = format!("sqlite://{file}?mode=rwc");
    Mock::given(method("POST"))
        .and(path("/api/v1/channels/32/messages"))
        .and(body_partial_json(
            json!({"buttons":[{"id":"verify:begin:1"},{"id":"verify:help"}]}),
        ))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&http)
        .await;
    let run = async {
        let mut socket = start(&listener).await;
        channels(&mut socket, "gate").await;
        let settings = answer(&http, &mut socket, event(1, "verify:settings", "20", "1")).await;
        assert_eq!(settings["menus"][0]["choices"][0]["value"], "11");
        assert_eq!(settings["menus"][0]["choices"].as_array().unwrap().len(), 1);
        let role = answer(&http, &mut socket, select(2, "verify:role:0:0", "11")).await;
        assert!(role.to_string().contains("guard:apply:2"));
        let saved = answer(&http, &mut socket, event(3, "guard:apply:2", "20", "1")).await;
        assert_eq!(saved["menus"][0]["id"], "verify:channel:1:0");
        let foreign = answer(&http, &mut socket, select(4, "verify:channel:1:0", "31")).await;
        assert!(!foreign.to_string().contains("guard:apply"));
        let preview = answer(&http, &mut socket, select(5, "verify:channel:1:0", "32")).await;
        assert_eq!(preview["private"], true);
        assert!(preview["content"].as_str().unwrap().contains("#gate"));
        channels(&mut socket, "renamed").await;
        let stale = answer(&http, &mut socket, event(6, "guard:apply:5", "20", "1")).await;
        assert_eq!(stale["cards"][0]["title"], "Refresh required");
        let _preview = answer(&http, &mut socket, select(7, "verify:channel:1:0", "32")).await;
        assert!(
            !http
                .received_requests()
                .await
                .unwrap()
                .iter()
                .any(|r| r.url.path().contains("/channels/"))
        );
        let result = answer(&http, &mut socket, event(8, "guard:apply:7", "20", "1")).await;
        assert_eq!(result["cards"][0]["title"], "Confirmed", "{result}");
        assert_eq!(result["private"], true);
        let _replay = answer(&http, &mut socket, event(9, "guard:apply:7", "20", "1")).await;
        let saved = answer(&http, &mut socket, event(10, "verify:settings", "20", "1")).await;
        assert_eq!(saved["cards"][0]["fields"][1]["value"], "#renamed");
        Ok(())
    };
    timeout(
        Duration::from_secs(12),
        run_with_settings(&http, &listener, None, run, Some(("public", &url))),
    )
    .await
    .unwrap()
    .unwrap();
    remove_fixture(&file).await;
}

#[tokio::test]
async fn log_routes_keep_membership_and_staff_events_separate_across_restart() {
    let http = MockServer::start().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let file = format!(
        "routes-{}-{}.sqlite3",
        std::process::id(),
        http.address().port()
    );
    assert!(!std::path::Path::new(&file).exists());
    let url = format!("sqlite://{file}?mode=rwc");
    let joins = Mock::given(method("POST"))
        .and(path("/api/v1/channels/32/messages"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount_as_scoped(&http)
        .await;
    let staff = Mock::given(method("POST"))
        .and(path("/api/v1/channels/33/messages"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount_as_scoped(&http)
        .await;
    for pass in 0..2 {
        let run = async {
            let mut socket = start(&listener).await;
            channels(&mut socket, "joins").await;
            if pass == 0 {
                let denied =
                    answer(&http, &mut socket, event(1, "guard:routes:0", "21", "1")).await;
                assert!(denied.get("menus").is_none());
                let invalid = answer(&http, &mut socket, select(2, "guard:routes:0", "31")).await;
                assert!(!invalid.to_string().contains("guard:routes:save"));
                for (id, channel, bit) in [(3, "32", 0), (6, "33", 2)] {
                    let _editor =
                        answer(&http, &mut socket, select(id, "guard:routes:0", channel)).await;
                    let _toggle = answer(
                        &http,
                        &mut socket,
                        event(id + 1, &format!("guard:routes:{bit}:{id}"), "20", "1"),
                    )
                    .await;
                    let saved = answer(
                        &http,
                        &mut socket,
                        event(id + 2, &format!("guard:routes:save:{}", id + 1), "20", "1"),
                    )
                    .await;
                    assert_eq!(saved["cards"][0]["title"], "Saved", "{saved}");
                }
            } else {
                let list = answer(&http, &mut socket, event(9, "guard:routes:0", "20", "1")).await;
                assert_eq!(list["cards"][0]["fields"].as_array().unwrap().len(), 2);
                for server in ["11", "10"] {
                    socket
                        .send(Message::text(
                            json!({"t":"MEMBER_JOIN","d":{"server_id":server,"user_id":"44"}})
                                .to_string(),
                        ))
                        .await
                        .unwrap();
                }
                let mut warn = event(10, "warn", "20", "1");
                warn["options"] = json!({"member":"42","reason":"PRIVATE REASON"});
                let review = answer(&http, &mut socket, warn).await;
                assert!(review.to_string().contains("moderate:apply:10"), "{review}");
                let _saved = answer(
                    &http,
                    &mut socket,
                    event(11, "moderate:apply:10", "20", "1"),
                )
                .await;
                joins.wait_until_satisfied().await;
                staff.wait_until_satisfied().await;
                let _edit = answer(&http, &mut socket, select(12, "guard:routes:0", "32")).await;
                let _clear = answer(
                    &http,
                    &mut socket,
                    event(13, "guard:routes:off:12", "20", "1"),
                )
                .await;
                let _save = answer(
                    &http,
                    &mut socket,
                    event(14, "guard:routes:save:13", "20", "1"),
                )
                .await;
                let list = answer(&http, &mut socket, event(15, "guard:routes:0", "20", "1")).await;
                assert_eq!(list["cards"][0]["fields"].as_array().unwrap().len(), 1);
            }
            Ok(())
        };
        timeout(
            Duration::from_secs(12),
            run_with_settings(&http, &listener, None, run, Some(("public", &url))),
        )
        .await
        .unwrap()
        .unwrap();
    }
    for request in http
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path().contains("/channels/"))
    {
        let body = request.body_json::<Value>().unwrap();
        assert!(!body.to_string().contains("PRIVATE REASON"));
        // Localized context lines, never raw operation codes or free text.
        let text = body["cards"][0]["text"].as_str().unwrap();
        assert!(!text.contains("member.join") && !text.contains("warn.grant"));
        assert_eq!(
            text,
            if request.url.path().contains("/32/") {
                "Joined the server."
            } else {
                "One warning recorded."
            }
        );
    }
    remove_fixture(&file).await;
}

async fn answer(http: &MockServer, socket: &mut TestSocket, e: Value) -> Value {
    let path = format!("/api/v1/interactions/{}/fixture", e["id"].as_str().unwrap());
    exchange(http, socket, (e, json!({}))).await;
    http.received_requests()
        .await
        .unwrap()
        .into_iter()
        .find(|r| r.url.path() == path)
        .unwrap()
        .body_json()
        .unwrap()
}

async fn grant(http: &MockServer, socket: &mut TestSocket, id: u32, rev: i64, power: &str) {
    let mut pick = event(id, &format!("access:12:{rev}"), "20", "1");
    pick["kind"] = json!("menu");
    pick["values"] = json!([power]);
    let review = answer(http, socket, pick).await;
    assert_eq!(
        review["buttons"][1]["id"],
        format!("guard:apply:{id}"),
        "{review}"
    );
    let view = answer(
        http,
        socket,
        event(id + 1, &format!("guard:apply:{id}"), "20", "1"),
    )
    .await;
    assert_eq!(view["cards"][0]["title"], "Role → action", "{view}");
}

#[tokio::test]
async fn guard_requires_both_grants_and_stops_on_refusal_or_revocation() {
    let http = MockServer::start().await;
    let file = format!(
        "guard-{}-{}.sqlite3",
        std::process::id(),
        http.address().port()
    );
    assert!(!std::path::Path::new(&file).exists());
    let url = format!("sqlite://{file}?mode=rwc");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    for (id, status) in [("42", 204), ("43", 403)] {
        Mock::given(method("PUT"))
            .and(path(format!("/api/v1/servers/10/bans/{id}")))
            .respond_with(
                ResponseTemplate::new(status)
                    .set_body_json(json!({"code":"forbidden","message":"no"})),
            )
            .expect(1)
            .mount(&http)
            .await;
    }
    for bits in ["1024", "3088"] {
        Mock::given(method("PATCH"))
            .and(path("/api/v1/servers/10/roles/10"))
            .and(body_partial_json(json!({"permissions":bits})))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&http)
            .await;
    }
    let run = async {
        let mut socket = start(&listener).await;
        let batch = |id, mask: &str| {
            let mut e = event(id, "mass", "21", mask);
            e["options"] = json!({"action":"ban","members":"42,43,44","reason":"fixture"});
            e
        };
        let denied = answer(&http, &mut socket, batch(1, "1")).await;
        assert_eq!(denied["cards"][0]["title"], "Access unavailable");
        grant(&http, &mut socket, 2, 0, "ban").await;
        assert_eq!(answer(&http, &mut socket, batch(4, "0")).await, denied);
        let preview = answer(&http, &mut socket, batch(5, "64")).await;
        assert_eq!(preview["buttons"][1]["id"], "guard:apply:5", "{preview}");
        let mut wrong = event(6, "guard:apply:5", "21", "64");
        wrong["channel"] = json!({"id":"31"});
        assert_eq!(
            answer(&http, &mut socket, wrong).await["cards"][0]["title"],
            "Refresh required"
        );
        let result = answer(&http, &mut socket, event(7, "guard:apply:5", "21", "64")).await;
        let report = result["cards"][0]["text"].as_str().unwrap();
        assert!(
            report.contains("Confirmed")
                && report.contains("Refused")
                && report.contains("Skipped"),
            "{result}"
        );
        assert_eq!(
            answer(&http, &mut socket, event(8, "guard:apply:5", "21", "64")).await["cards"][0]["title"],
            "Refresh required"
        );
        answer(&http, &mut socket, batch(9, "64")).await;
        grant(&http, &mut socket, 10, 1, "ban").await;
        assert_eq!(
            answer(&http, &mut socket, event(12, "guard:apply:9", "21", "64")).await["cards"][0]["title"],
            "Refresh required"
        );
        grant(&http, &mut socket, 13, 2, "lockdown").await;
        for (id, bits) in [(15, "3088"), (17, "1024")] {
            socket
                .send(Message::text(
                    json!({"t":"SERVER_UPDATE","d":snapshot(bits)}).to_string(),
                ))
                .await
                .unwrap();
            let view = answer(&http, &mut socket, event(id, "lockdown", "21", "6")).await;
            assert_eq!(
                view["buttons"][1]["id"],
                format!("guard:apply:{id}"),
                "{view}"
            );
            let result = answer(
                &http,
                &mut socket,
                event(id + 1, &format!("guard:apply:{id}"), "21", "6"),
            )
            .await;
            assert_eq!(result["cards"][0]["text"], "Confirmed", "{result}");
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
    remove_fixture(&file).await;
    assert_eq!(
        http.received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.method.as_str() != "POST")
            .count(),
        4
    );
}

#[tokio::test]
async fn verification_rechecks_roles_and_only_publishes_the_confirmed_panel() {
    let http = MockServer::start().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let file = format!(
        "verify-{}-{}.sqlite3",
        std::process::id(),
        http.address().port()
    );
    assert!(!std::path::Path::new(&file).exists());
    let url = format!("sqlite://{file}?mode=rwc");
    Mock::given(method("POST"))
        .and(path("/api/v1/media"))
        .respond_with(ResponseTemplate::new(201).set_body_json("u-code"))
        .expect(1)
        .mount(&http)
        .await;
    let run = async {
        let mut socket = start(&listener).await;
        let mut invalid = event(1, "verify", "20", "1");
        invalid["options"] = json!({"role":"12"});
        let refused = answer(&http, &mut socket, invalid).await;
        assert!(!refused.to_string().contains("guard:apply"));
        let mut setup = event(2, "verify", "20", "1");
        setup["options"] = json!({"role":"11"});
        let preview = answer(&http, &mut socket, setup).await;
        assert_eq!(preview["private"], true);
        let saved = answer(&http, &mut socket, event(3, "guard:apply:2", "20", "1")).await;
        assert_eq!(saved["cards"][0]["title"], "Saved", "{saved}");
        let publish = answer(&http, &mut socket, event(4, "verify:publish", "20", "1")).await;
        assert_eq!(publish["private"], true);
        let panel = answer(&http, &mut socket, event(5, "guard:apply:4", "20", "1")).await;
        assert_ne!(panel["private"], true);
        assert_eq!(panel["buttons"][0]["id"], "verify:begin:1");
        let challenge = answer(&http, &mut socket, event(6, "verify:begin:1", "42", "0")).await;
        assert_eq!(challenge["private"], true);
        assert_ne!(challenge["update"], true);
        assert_eq!(challenge["cards"][0]["picture"], "u-code");
        let again = answer(&http, &mut socket, event(16, "verify:begin:1", "42", "0")).await;
        assert_eq!(again["buttons"][0]["id"], "verify:type:6");
        let other = answer(&http, &mut socket, event(7, "verify:type:6", "43", "0")).await;
        assert!(other.get("form").is_none());
        let form = answer(&http, &mut socket, event(8, "verify:type:6", "42", "0")).await;
        assert_eq!(form["form"]["id"], "verify:answer:6");
        let mut changed = snapshot("3088");
        changed["roles"][1]["permissions"] = json!("1");
        socket
            .send(Message::text(
                json!({"t":"SERVER_UPDATE","d":changed}).to_string(),
            ))
            .await
            .unwrap();
        let stale = answer(&http, &mut socket, event(9, "verify:begin:1", "42", "0")).await;
        assert!(stale.to_string().contains("Verification paused"));
        assert!(stale["cards"][0].get("picture").is_none());
        Ok(())
    };
    timeout(
        Duration::from_secs(12),
        run_with_settings(&http, &listener, None, run, Some(("10:20", &url))),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(
        http.received_requests()
            .await
            .unwrap()
            .iter()
            .all(|r| r.method.as_str() == "POST")
    );
    remove_fixture(&file).await;
}

#[tokio::test]
async fn public_setup_needs_current_context_and_resumes_without_losing_explicit_access() {
    let http = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/bot"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id":"77"})))
        .expect(0)
        .mount(&http)
        .await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let file = format!(
        "setup-{}-{}.sqlite3",
        std::process::id(),
        http.address().port()
    );
    assert!(!std::path::Path::new(&file).exists());
    let url = format!("sqlite://{file}?mode=rwc");
    for pass in 0..3 {
        let run = async {
            let mut socket = start(&listener).await;
            if pass == 0 {
                for (i, field) in ["permissions", "person", "server_id", "channel"]
                    .into_iter()
                    .enumerate()
                {
                    let mut e = event(i as u32 + 1, "setup", "20", "1");
                    e.as_object_mut().unwrap().remove(field);
                    assert!(
                        answer(&http, &mut socket, e).await["buttons"]
                            .as_array()
                            .is_none_or(|b| b.len() < 2)
                    );
                }
                let denied = answer(&http, &mut socket, event(5, "setup", "21", "1")).await;
                assert_eq!(denied["cards"][0]["title"], "Cannot verify access");
                let mut other = event(6, "setup", "20", "1");
                other["channel"] = json!({"id":"31"});
                assert_eq!(answer(&http, &mut socket, other).await, denied);
                let mut explicit = event(7, "setup", "42", "0");
                explicit["server_id"] = json!("11");
                explicit["channel"] = json!({"id":"31"});
                assert_eq!(
                    answer(&http, &mut socket, explicit).await["cards"][0]["title"],
                    "Welcome to Quesadilla"
                );
                for (id, name) in [
                    (8, "setup"),
                    (9, "cfg:it:8"),
                    (10, "cfg:emoji:9"),
                    (11, "cfg:review:10"),
                ] {
                    let reply = answer(&http, &mut socket, event(id, name, "20", "1")).await;
                    if id == 11 {
                        assert_eq!(reply["cards"][0]["title"], "Permessi del bot", "{reply}");
                    }
                }
            } else if pass == 1 {
                let resumed = answer(&http, &mut socket, event(12, "setup", "20", "1")).await;
                assert_eq!(
                    resumed["cards"][0]["fields"][0]["name"], "Icone",
                    "{resumed}"
                );
                let done = answer(&http, &mut socket, event(13, "cfg:finish:12", "20", "1")).await;
                assert_eq!(done["cards"][0]["title"], "Riepilogo", "{done}");
                assert_eq!(done["cards"].as_array().unwrap().len(), 1);
                let inspect = answer(
                    &http,
                    &mut socket,
                    event(16, "cfg:permissions:13", "20", "1"),
                )
                .await;
                assert_eq!(inspect["cards"][0]["title"], "Permessi del bot");
                assert!(!inspect.to_string().contains("cfg:finish:"));
                let back = answer(&http, &mut socket, event(17, "cfg:summary:16", "20", "1")).await;
                assert_eq!(back["cards"], done["cards"]);
            } else {
                assert_eq!(
                    answer(&http, &mut socket, event(14, "setup", "20", "1")).await["cards"][0]["title"],
                    "Configura Quesadilla"
                );
                let mut check = event(15, "utility-bot", "21", "0");
                check["kind"] = json!("button");
                let bot = answer(&http, &mut socket, check).await;
                assert_eq!(bot["private"], true);
                assert_eq!(bot["cards"][0]["title"], "Permessi del bot");
                assert_eq!(bot["cards"].as_array().unwrap().len(), 1);
                assert!(
                    bot["buttons"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .all(|b| b.get("url").is_none())
                );
            }
            Ok(())
        };
        timeout(
            Duration::from_secs(12),
            run_with_settings(&http, &listener, None, run, Some(("public,11:42", &url))),
        )
        .await
        .unwrap()
        .unwrap();
    }
    remove_fixture(&file).await;
}

#[tokio::test]
async fn navigation_retires_only_the_previous_private_page_in_the_same_scope() {
    let http = MockServer::start().await;
    let file = format!(
        "navigation-{}-{}.sqlite3",
        std::process::id(),
        http.address().port()
    );
    assert!(!std::path::Path::new(&file).exists());
    let database = format!("sqlite://{file}?mode=rwc");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let first = Mock::given(method("DELETE"))
        .and(path("/api/v1/interactions/1/fixture"))
        .respond_with(ResponseTemplate::new(404))
        .expect(1)
        .mount_as_scoped(&http)
        .await;
    let next = Mock::given(method("DELETE"))
        .and(path("/api/v1/interactions/6/fixture"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount_as_scoped(&http)
        .await;
    let run = async {
        let mut socket = start(&listener).await;
        let about = answer(&http, &mut socket, event(1, "about", "20", "1")).await;
        assert_eq!(about["private"], true);
        let mut other_server = event(2, "about", "20", "1");
        other_server["server_id"] = json!("11");
        let mut other_channel = event(3, "permissions", "20", "1");
        other_channel["channel"] = json!({"id":"31"});
        for e in [
            other_server,
            other_channel,
            event(4, "permissions", "21", "0"),
            event(5, "ping", "20", "1"),
            event(6, "setup", "20", "1"),
            event(7, "cfg:it:6", "20", "1"),
        ] {
            let id = e["id"].clone();
            let page = answer(&http, &mut socket, e).await;
            if id == "6" || id == "7" {
                assert_eq!(page["private"], true);
                assert!(page.get("update").is_none());
            }
        }
        first.wait_until_satisfied().await;
        next.wait_until_satisfied().await;
        Ok(())
    };
    timeout(
        TIMEOUT,
        run_with_settings(&http, &listener, None, run, Some(("public", &database))),
    )
    .await
    .unwrap()
    .unwrap();
    remove_fixture(&file).await;
    let requests = http.received_requests().await.unwrap();
    assert_eq!(
        requests
            .iter()
            .filter(|r| r.method.as_str() == "DELETE")
            .count(),
        2
    );
}

/// The exact overwrite evidence from the reported server: community grants
/// with invites and screen sharing, management bits only in deny rules, over
/// mixed category, text and forum channels.
async fn probed(socket: &mut TestSocket, inviteless: bool) {
    let mut s = snapshot("3088");
    // Nonzero base: create invites + share screen and camera are ordinary
    // community permissions and must not block verification.
    s["roles"][1]["permissions"] = json!("4194320");
    let allow_a = if inviteless { "328704" } else { "328720" };
    for (id, kind, name, allow, deny) in [
        ("50", "category", "community", allow_a, "7514120"),
        ("51", "text", "lounge", "363536", "7479304"),
        ("52", "forum", "help", "363536", "139272"),
        ("53", "text", "stage", allow_a, "174088"),
    ] {
        s["channels"].as_array_mut().unwrap().push(json!({
            "id":id, "name":name, "kind":kind,
            "overwrites":[
                {"member":false,"target":"10","allow":"0","deny":"1024"},
                {"member":false,"target":"11","allow":allow,"deny":deny}
            ]
        }));
    }
    socket
        .send(Message::text(
            json!({"t":"SERVER_UPDATE","d":s}).to_string(),
        ))
        .await
        .unwrap();
}

#[tokio::test]
async fn verification_accepts_community_grants_and_diagnoses_unsafe_rules() {
    let http = MockServer::start().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let file = format!(
        "masks-{}-{}.sqlite3",
        std::process::id(),
        http.address().port()
    );
    assert!(!std::path::Path::new(&file).exists());
    let url = format!("sqlite://{file}?mode=rwc");
    sqlx::any::install_default_drivers();
    let run = async {
        let mut socket = start(&listener).await;
        probed(&mut socket, false).await;
        let review = answer(&http, &mut socket, select(1, "verify:role:0:0", "11")).await;
        let text = review.to_string();
        // Community base and channel grants pass review with named flags;
        // deny rules are shown as denies, never counted as grants.
        for label in [
            "guard:apply:1",
            "Create invites",
            "Share screen and camera",
            "#lounge",
            "#help",
        ] {
            assert!(text.contains(label), "{label} missing in {text}");
        }
        assert!(text.contains("Manage messages"), "{text}");
        assert!(text.contains('−'), "deny rules must be visible in {text}");
        let saved = answer(&http, &mut socket, event(2, "guard:apply:1", "20", "1")).await;
        assert_eq!(saved["menus"][0]["id"], "verify:channel:1:0", "{saved}");

        // While the saved role is valid, the diagnostic picker is visible and
        // explains exactly why an excluded role cannot be chosen.
        let valid_settings =
            answer(&http, &mut socket, event(8, "verify:settings", "20", "1")).await;
        let blocked_id = valid_settings["menus"]
            .as_array()
            .and_then(|menus| {
                menus
                    .iter()
                    .find(|menu| {
                        menu["id"]
                            .as_str()
                            .is_some_and(|id| id.starts_with("verify:blocked:"))
                    })
                    .and_then(|menu| menu["id"].as_str())
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| panic!("blocked picker missing in {valid_settings}"));
        let diagnosed = answer(&http, &mut socket, select(9, &blocked_id, "13")).await;
        assert!(diagnosed.to_string().contains("own role"), "{diagnosed}");

        // Revoking invites from the stored evidence pauses verification.
        probed(&mut socket, true).await;
        let paused = answer(&http, &mut socket, event(3, "verify:settings", "20", "1")).await;
        assert!(
            paused.to_string().contains("Verification paused"),
            "{paused}"
        );
        // The drifted-but-safe role offers the direct review route, which
        // reopens the approval flow.
        assert!(
            paused.to_string().contains("verify:review:1:0"),
            "review button missing in {paused}"
        );
        let reopened = answer(&http, &mut socket, event(7, "verify:review:1:0", "20", "1")).await;
        assert!(reopened.to_string().contains("guard:apply:7"), "{reopened}");
        let again = answer(&http, &mut socket, select(4, "verify:role:1:0", "11")).await;
        assert!(again.to_string().contains("guard:apply:4"), "{again}");

        // A management grant in one channel is never confirmable and the
        // rejection names the flag and the channel.
        let mut s = snapshot("3088");
        // Zeroed here so the ticket-staff reservation below is what refuses
        // the role, not its fixture base permissions.
        s["roles"][2]["permissions"] = json!("0");
        s["channels"].as_array_mut().unwrap().push(json!({
            "id":"54","name":"backstage","kind":"text",
            "overwrites":[{"member":false,"target":"11","allow":"1032","deny":"0"}]
        }));
        socket
            .send(Message::text(
                json!({"t":"SERVER_UPDATE","d":s}).to_string(),
            ))
            .await
            .unwrap();
        let unsafe_review = answer(&http, &mut socket, select(5, "verify:role:1:0", "11")).await;
        assert!(
            !unsafe_review.to_string().contains("guard:apply"),
            "{unsafe_review}"
        );
        assert!(
            unsafe_review.to_string().contains("Manage channels"),
            "{unsafe_review}"
        );
        assert!(
            unsafe_review.to_string().contains("#backstage"),
            "{unsafe_review}"
        );

        // A role pinned as ticket-channel staff is refused even with zero
        // permissions, with the reason spelled out.
        let pool = sqlx::AnyPool::connect(&url).await.unwrap();
        sqlx::query(
            "INSERT INTO ticket_channels(server_id,ticket_id,requester,case_number,subject,body,topic,settings,staff_role,state,updated_at)
             VALUES ('10','t1','42',1,'s','b','support','{\"category\":\"50\",\"staff\":\"12\",\"prefix\":\"ticket\",\"template_revision\":1}','12','open',1)",
        )
        .execute(&pool)
        .await
        .unwrap();
        let staff_review = answer(&http, &mut socket, select(6, "verify:role:1:0", "12")).await;
        assert!(
            staff_review.to_string().contains("ticket"),
            "{staff_review}"
        );
        assert!(
            !staff_review.to_string().contains("guard:apply"),
            "{staff_review}"
        );
        pool.close().await;
        Ok(())
    };
    timeout(
        Duration::from_secs(15),
        run_with_settings(&http, &listener, None, run, Some(("public", &url))),
    )
    .await
    .unwrap()
    .unwrap();
    remove_fixture(&file).await;
}

#[tokio::test]
async fn verification_zero_base_review_pages_then_applies_only_at_the_end() {
    let http = MockServer::start().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let file = format!(
        "pages-{}-{}.sqlite3",
        std::process::id(),
        http.address().port()
    );
    assert!(!std::path::Path::new(&file).exists());
    let url = format!("sqlite://{file}?mode=rwc");
    sqlx::any::install_default_drivers();
    let run = async {
        let mut socket = start(&listener).await;
        // Zero base permissions, thirteen grant overwrites, one deny-only
        // overwrite and one everyone-neutral channel: fourteen role rules
        // span three review pages of five.
        let mut s = snapshot("3088");
        for i in 0..13 {
            s["channels"].as_array_mut().unwrap().push(json!({
                "id":(60+i).to_string(), "name":format!("grant-{i}"), "kind":"text",
                "overwrites":[
                    {"member":false,"target":"10","allow":"0","deny":"1024"},
                    {"member":false,"target":"11","allow":"328720","deny":"0"}
                ]
            }));
        }
        s["channels"].as_array_mut().unwrap().push(json!({
            "id":"73","name":"denied","kind":"text",
            "overwrites":[{"member":false,"target":"11","allow":"0","deny":"7514120"}]
        }));
        s["channels"].as_array_mut().unwrap().push(json!({
            "id":"74","name":"visible","kind":"text",
            "overwrites":[{"member":false,"target":"11","allow":"328720","deny":"0"}]
        }));
        socket
            .send(Message::text(
                json!({"t":"SERVER_UPDATE","d":s}).to_string(),
            ))
            .await
            .unwrap();
        let first = answer(&http, &mut socket, select(1, "verify:role:0:0", "11")).await;
        let text = first.to_string();
        assert!(
            !text.contains("guard:apply"),
            "page one must not apply: {text}"
        );
        // Identical rules group into a single field: page one has five grant
        // channels with the same allow/deny/visibility, so exactly one field
        // lists all five names instead of five repeated fields.
        let fields = first["cards"][0]["fields"].as_array().unwrap();
        let grouped: Vec<_> = fields
            .iter()
            .filter(|field| {
                field["name"]
                    .as_str()
                    .is_some_and(|name| name.contains("grant-0"))
            })
            .collect();
        assert_eq!(grouped.len(), 1, "one grouped field: {text}");
        let names = grouped[0]["name"].as_str().unwrap();
        for i in 0..5 {
            assert!(
                names.contains(&format!("grant-{i}")),
                "grouped names: {names}"
            );
        }
        assert!(
            grouped[0]["value"]
                .as_str()
                .is_some_and(|v| v.contains("Allow")),
            "group renders the allow line"
        );
        let next = first["buttons"]
            .as_array()
            .and_then(|buttons| {
                buttons
                    .iter()
                    .filter_map(|button| button["id"].as_str())
                    .find(|id| id.starts_with("verify:next:"))
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| panic!("next button missing on page one: {text}"));
        let second = answer(&http, &mut socket, event(2, &next, "20", "1")).await;
        let text = second.to_string();
        assert!(
            !text.contains("guard:apply"),
            "page two must not apply: {text}"
        );
        let next = second["buttons"]
            .as_array()
            .and_then(|buttons| {
                buttons
                    .iter()
                    .filter_map(|button| button["id"].as_str())
                    .find(|id| id.starts_with("verify:next:"))
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| panic!("next button missing on page two: {text}"));
        let third = answer(&http, &mut socket, event(3, &next, "20", "1")).await;
        let text = third.to_string();
        assert!(
            text.contains("guard:apply"),
            "the last page must offer apply: {text}"
        );
        assert!(
            text.contains('\u{2212}'),
            "deny rules render with the marker: {text}"
        );
        // Page three mixes three distinct rules: the remaining grants, the
        // deny-only channel and the everyone-neutral channel stay separate.
        let fields = third["cards"][0]["fields"].as_array().unwrap();
        let grants: Vec<_> = fields
            .iter()
            .filter(|field| {
                field["name"]
                    .as_str()
                    .is_some_and(|name| name.contains("grant-"))
            })
            .collect();
        assert_eq!(grants.len(), 1, "grant group stays collapsed: {text}");
        for separate in ["denied", "visible"] {
            assert!(
                fields.iter().any(|field| {
                    field["name"]
                        .as_str()
                        .is_some_and(|name| name.contains(separate))
                }),
                "{separate} keeps its own group: {text}"
            );
        }
        let visible = fields
            .iter()
            .find(|field| {
                field["name"]
                    .as_str()
                    .is_some_and(|name| name.contains("visible"))
            })
            .unwrap();
        let visible_value = visible["value"].as_str().unwrap();
        assert!(
            visible_value.contains("Allow")
                && !visible_value.contains('\u{2212}')
                && visible_value.contains("@everyone"),
            "identical allow with open visibility stays separate and asks the owner to check: {visible_value}"
        );
        assert!(
            third["cards"][0]["footer"]
                .as_str()
                .is_some_and(|footer| footer.contains("3/3")),
            "page position is visible: {text}"
        );
        Ok(())
    };
    timeout(
        Duration::from_secs(15),
        run_with_settings(&http, &listener, None, run, Some(("public", &url))),
    )
    .await
    .unwrap()
    .unwrap();
    remove_fixture(&file).await;
}

#[tokio::test]
async fn security_log_updates_in_place_before_the_next_private_page_retires_it() {
    let http = MockServer::start().await;
    let file = format!(
        "security-log-navigation-{}-{}.sqlite3",
        std::process::id(),
        http.address().port()
    );
    assert!(!std::path::Path::new(&file).exists());
    let database = format!("sqlite://{file}?mode=rwc");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let run = async {
        let mut socket = start(&listener).await;
        let security = answer(&http, &mut socket, event(1, "guard", "20", "1")).await;
        assert_eq!(security["private"], true);
        assert!(security.get("update").is_none(), "{security}");
        let log = answer(&http, &mut socket, event(2, "guard:log:0", "20", "1")).await;
        assert_eq!(log["private"], true);
        assert_eq!(log["update"], true, "{log}");
        tokio::time::sleep(Duration::from_millis(1200)).await;
        let early = http.received_requests().await.unwrap();
        assert!(
            early.iter().all(|r| {
                r.method.as_str() != "DELETE" || r.url.path() != "/api/v1/interactions/1/fixture"
            }),
            "an in-place log update must not withdraw its own page: {early:?}"
        );
        let next = answer(&http, &mut socket, event(3, "guard", "20", "1")).await;
        assert_eq!(next["private"], true);
        assert!(next.get("update").is_none(), "{next}");
        tokio::time::sleep(Duration::from_millis(1600)).await;
        Ok(())
    };
    timeout(
        TIMEOUT,
        run_with_settings(&http, &listener, None, run, Some(("10:20", &database))),
    )
    .await
    .unwrap()
    .unwrap();
    remove_fixture(&file).await;
    let requests = http.received_requests().await.unwrap();
    assert_eq!(
        requests
            .iter()
            .filter(|r| {
                r.method.as_str() == "DELETE" && r.url.path() == "/api/v1/interactions/1/fixture"
            })
            .count(),
        1,
        "the superseded security page retires exactly once: {requests:?}"
    );
}

#[tokio::test]
async fn lockdown_reviews_and_receipts_are_not_retired_as_navigation() {
    let http = MockServer::start().await;
    let file = format!(
        "lockdown-navigation-{}-{}.sqlite3",
        std::process::id(),
        http.address().port()
    );
    assert!(!std::path::Path::new(&file).exists());
    let database = format!("sqlite://{file}?mode=rwc");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    Mock::given(method("PATCH"))
        .and(path("/api/v1/servers/10/roles/10"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&http)
        .await;
    let run = async {
        let mut socket = start(&listener).await;
        grant(&http, &mut socket, 1, 0, "lockdown").await;
        let review = answer(&http, &mut socket, event(4, "lockdown", "21", "6")).await;
        assert_eq!(review["buttons"][1]["id"], "guard:apply:4", "{review}");
        let security = answer(&http, &mut socket, event(5, "guard", "21", "6")).await;
        assert_eq!(security["private"], true, "{security}");
        tokio::time::sleep(Duration::from_millis(1200)).await;
        let before_apply = http.received_requests().await.unwrap();
        assert!(
            before_apply.iter().all(|r| {
                r.method.as_str() != "DELETE" || r.url.path() != "/api/v1/interactions/4/fixture"
            }),
            "an active lockdown review is not disposable navigation: {before_apply:?}"
        );
        let receipt = answer(&http, &mut socket, event(6, "guard:apply:4", "21", "6")).await;
        assert_eq!(receipt["update"], true, "{receipt}");
        let next = answer(&http, &mut socket, event(7, "guard", "21", "6")).await;
        assert_eq!(next["private"], true, "{next}");
        tokio::time::sleep(Duration::from_millis(1600)).await;
        Ok(())
    };
    timeout(
        TIMEOUT,
        run_with_settings(&http, &listener, None, run, Some(("10:20", &database))),
    )
    .await
    .unwrap()
    .unwrap();
    remove_fixture(&file).await;
    let requests = http.received_requests().await.unwrap();
    assert!(
        requests.iter().all(|r| {
            r.method.as_str() != "DELETE" || r.url.path() != "/api/v1/interactions/4/fixture"
        }),
        "the in-place lockdown receipt must remain visible: {requests:?}"
    );
}

/// The ticket root command, the faq command and a rapid burst of navigation
/// clicks all flow through the same retirement queue: every superseded page
/// is withdrawn exactly once, concurrently, well inside the interaction
/// budget. A serialized head-of-line queue could never finish twelve
/// withdrawals inside the scenario timeout.
#[tokio::test]
async fn navigation_burst_covers_ticket_root_and_faq_without_dropping_withdrawals() {
    let http = MockServer::start().await;
    let file = format!(
        "navigation-burst-{}-{}.sqlite3",
        std::process::id(),
        http.address().port()
    );
    assert!(!std::path::Path::new(&file).exists());
    let database = format!("sqlite://{file}?mode=rwc");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&http)
        .await;
    let run = async {
        let mut socket = start(&listener).await;
        let home = answer(&http, &mut socket, event(1, "ticket", "20", "1")).await;
        assert_eq!(home["private"], true, "ticket root: {home}");
        let settings = answer(&http, &mut socket, event(2, "desk:settings", "20", "1")).await;
        assert_eq!(settings["private"], true, "settings: {settings}");
        let faq = answer(&http, &mut socket, event(3, "faq", "20", "1")).await;
        assert_eq!(faq["private"], true, "faq: {faq}");
        // Ten further navigation clicks in rapid succession: more pages than
        // the retirement concurrency bound, so every page must still retire.
        let routes = ["about", "desk:settings", "setup"];
        for id in 4u32..=13 {
            let page = answer(
                &http,
                &mut socket,
                event(id, routes[(id as usize) % routes.len()], "20", "1"),
            )
            .await;
            assert_eq!(page["private"], true, "page {id}: {page}");
        }
        tokio::time::sleep(Duration::from_millis(2500)).await;
        Ok(())
    };
    timeout(
        TIMEOUT,
        run_with_settings(&http, &listener, None, run, Some(("10:20", &database))),
    )
    .await
    .unwrap()
    .unwrap();
    remove_fixture(&file).await;
    let requests = http.received_requests().await.unwrap();
    let mut withdrawn: Vec<&str> = requests
        .iter()
        .filter(|r| r.method.as_str() == "DELETE")
        .map(|r| r.url.path())
        .collect();
    withdrawn.sort();
    // Every superseded page retires exactly once; the final page stays.
    let mut expected: Vec<String> = (1u32..=12)
        .map(|id| format!("/api/v1/interactions/{id}/fixture"))
        .collect();
    expected.sort();
    assert_eq!(
        withdrawn.len(),
        expected.len(),
        "withdrawn {withdrawn:?} vs expected {expected:?}"
    );
    for id in 1u32..=12 {
        let path = format!("/api/v1/interactions/{id}/fixture");
        assert!(
            withdrawn.iter().filter(|p| **p == path).count() == 1,
            "interaction {id} withdrawn exactly once: {withdrawn:?}"
        );
    }
    assert!(
        !withdrawn.iter().any(|p| p.contains("/13/")),
        "the final page is never withdrawn: {withdrawn:?}"
    );
}

/// Disposable private navigation through the ticket setup flow retires only
/// the viewer's own previous page. Terminal answers — denials, receipts,
/// forms, shared panels — are never withdrawn.
#[tokio::test]
async fn ticket_setup_navigation_retires_private_pages_but_never_terminal_answers() {
    let http = MockServer::start().await;
    let file = format!(
        "ticket-navigation-{}-{}.sqlite3",
        std::process::id(),
        http.address().port()
    );
    assert!(!std::path::Path::new(&file).exists());
    let database = format!("sqlite://{file}?mode=rwc");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    for id in ["1", "2", "3"] {
        Mock::given(method("DELETE"))
            .and(path(format!("/api/v1/interactions/{id}/fixture")))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&http)
            .await;
    }
    let run = async {
        let mut socket = start(&listener).await;
        // setup -> ticket settings -> a terminal denial in between -> room
        // setup -> back to ticket settings, all as the same viewer.
        let setup = answer(&http, &mut socket, event(1, "setup", "20", "1")).await;
        assert_eq!(setup["private"], true);
        let settings = answer(&http, &mut socket, event(2, "desk:settings", "20", "1")).await;
        assert_eq!(settings["private"], true, "settings: {settings}");
        // A terminal answer between the pages: private, but never tracked,
        // so it is never withdrawn by what follows.
        let denied = answer(&http, &mut socket, event(9, "desk:room:bogus", "20", "1")).await;
        assert_eq!(denied["private"], true);
        let rooms = answer(&http, &mut socket, event(3, "desk:room:begin", "20", "1")).await;
        assert_eq!(rooms["private"], true, "rooms: {rooms}");
        let back = answer(&http, &mut socket, event(4, "desk:settings", "20", "1")).await;
        assert_eq!(back["private"], true);
        // Wait for the retirements to settle before the listener stops.
        tokio::time::sleep(Duration::from_millis(1600)).await;
        Ok(())
    };
    timeout(
        TIMEOUT,
        run_with_settings(&http, &listener, None, run, Some(("10:20", &database))),
    )
    .await
    .unwrap()
    .unwrap();
    remove_fixture(&file).await;
    let requests = http.received_requests().await.unwrap();
    let withdrawn: Vec<&str> = requests
        .iter()
        .filter(|r| r.method.as_str() == "DELETE")
        .map(|r| r.url.path())
        .collect();
    assert_eq!(
        withdrawn.len(),
        3,
        "exactly the three replaced pages: {withdrawn:?}"
    );
    assert!(
        !withdrawn.iter().any(|p| p.contains("/9/")),
        "terminal answer never withdrawn: {withdrawn:?}"
    );
    assert!(
        !withdrawn.iter().any(|p| p.contains("/4/")),
        "last page stays: {withdrawn:?}"
    );
}
