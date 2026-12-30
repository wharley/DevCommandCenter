use super::*;
use dcc_core::domain::project_testing::TestFlow;

fn environment(name: &str, address: TestAddress) -> TestEnvironment {
    TestEnvironment {
        name: name.into(),
        address,
        production: name == "Produção",
    }
}

fn testing() -> ProjectTesting {
    ProjectTesting {
        environments: vec![
            environment(
                "Local",
                TestAddress::Local {
                    command: "yarn dev".into(),
                    port: 3000,
                },
            ),
            environment(
                "Homologação",
                TestAddress::Url {
                    url: "https://staging.loja.test".into(),
                },
            ),
            environment(
                "Produção",
                TestAddress::Url {
                    url: "https://loja.test".into(),
                },
            ),
            environment(
                "Preview",
                TestAddress::Deploy {
                    environment: "Preview".into(),
                },
            ),
        ],
        flows: vec![TestFlow {
            name: "Comprar com Pix".into(),
            steps: vec!["Abra o carrinho".into(), "Pague".into()],
            ..Default::default()
        }],
        never: vec!["Usar cartão real".into()],
        ..Default::default()
    }
}

#[test]
fn a_test_runs_where_the_project_says() {
    let testing = testing();
    let first = target(&testing, None, None).unwrap();
    assert_eq!(
        (first.environment.as_str(), first.url.as_str()),
        ("Local", "http://localhost:3000")
    );
    // Each task's app has its own port.
    let own = target(&testing, None, Some("http://localhost:4123/cart")).unwrap();
    assert_eq!(own.environment, "Local");
    assert_eq!(own.url, "http://localhost:4123/cart");
    let live = target(&testing, None, Some("https://loja.test/checkout")).unwrap();
    assert!(live.production, "found by its address");
    // Never another site under an environment's name.
    for (name, url) in [
        ("Homologação", "https://loja.test/"),
        ("Homologação", "https://staging.loja.test.evil.test/"),
        ("Local", "https://staging.loja.test/"),
    ] {
        assert!(target(&testing, Some(name), Some(url)).is_err(), "{url}");
    }
    let wrong = target(&testing, Some("QA"), None).unwrap_err();
    assert!(wrong.contains("Homologação"), "{wrong}");
    // Its address is DCC's to find, never the agent's to say.
    let preview = target(&testing, Some("Preview"), None).unwrap();
    assert_eq!((preview.url.as_str(), preview.production, preview.unknown), ("", false, false));
    assert!(target(&testing, Some("Preview"), Some("https://evil.test")).is_err());
}

#[test]
fn without_a_file_the_local_app_is_tested_and_any_other_site_is_asked() {
    let none = ProjectTesting::default();
    assert!(target(&none, None, None).unwrap_err().contains("pass url"));
    let local = target(&none, Some("Local"), Some("http://127.0.0.1:5173/")).unwrap();
    assert!(!local.unknown);
    let site = target(&none, None, Some("https://app.example.com/x")).unwrap();
    assert!(site.unknown);
    assert_eq!(site.environment, "app.example.com");
    assert!(target(&testing(), None, Some("https://other.test/")).unwrap().unknown);
}

#[test]
fn flows_take_the_projects_steps_and_come_once() {
    let testing = testing();
    let asked = ["comprar com pix", "Comprar com Pix", "Ver o total"].map(String::from);
    let flows = flows(&testing, &asked);
    assert_eq!(flows.len(), 2);
    assert_eq!((flows[0].name.as_str(), flows[0].steps), ("Comprar com Pix", 2));
    assert_eq!(flows[1].steps, 0);
    let run = TestRun {
        id: "test-1".into(),
        flows,
        production: true,
        ..Default::default()
    };
    let told = plan(&testing, &run, Ok(()), "");
    for part in ["1. Abra o carrinho", "no written steps", "Usar cartão real", "look only"] {
        assert!(told.contains(part), "{part}\n{told}");
    }
    assert!(plan(&testing, &run, Err("fora".into()), "").contains("did not open: fora"));
}

#[test]
fn a_failed_test_is_run_again_twice_at_most() {
    let failed = TestRun {
        phase: TestRunPhase::Failed,
        ..Default::default()
    };
    let stopped = TestRun {
        phase: TestRunPhase::Stopped,
        ..Default::default()
    };
    assert_eq!(attempt(&[]), Ok(1));
    assert_eq!(attempt(&[failed.clone(), stopped, failed.clone()]), Ok(3));
    assert!(attempt(&[failed.clone(), failed.clone(), failed]).is_err());
}

#[test]
fn only_whole_calls_are_well_formed() {
    let ok = |name, arguments: Value| is_well_formed(name, Some(&arguments));
    let start = json!({"flows": ["Comprar"], "reason": "Ver o total", "url": "http://localhost:3000"});
    assert!(ok(START, start));
    assert!(!ok(START, json!({"flows": [], "reason": "x"})));
    assert!(!ok(START, json!({"flows": ["a"], "reason": "x", "url": "file:///etc/passwd"})));
    assert!(!ok(START, json!({"flows": ["a"], "reason": "x", "url": "http://example.com"})));
    assert!(ok(NEEDS_PERSON, json!({"testId": "t", "reason": "Entre na conta"})));
    assert!(!ok(NEEDS_PERSON, json!({"testId": "t", "reason": " "})));
    let flow = json!({"name": "Comprar", "status": "passed", "note": "Pago."});
    assert!(ok(REPORT, json!({"testId": "t", "flows": [flow]})));
    let odd = json!({"name": "Comprar", "status": "maybe", "note": "Pago."});
    assert!(!ok(REPORT, json!({"testId": "t", "flows": [odd]})));
}

#[test]
fn a_command_is_shown_whole_and_only_for_this_computer() {
    let start = |command: &str| {
        let call = json!({"flows": ["a"], "reason": "x", "url": "http://localhost:4100", "command": command});
        is_well_formed(START, Some(&call))
    };
    assert!(start("PORT=4100 yarn dev"));
    assert!(!start(" "));
    assert!(!start("yarn dev\nrm -rf ~"), "a second line");
    assert!(!start("yarn dev \u{202e}cod"), "turned around");
    assert!(!start(&"x".repeat(MAX_COMMAND_CHARS + 1)));

    let testing = testing();
    let command = |environment, url: Option<&str>, asked, up| {
        let target = target(&testing, environment, url).unwrap();
        app_command(&testing, &target, asked, up)
    };
    let own = Some("http://localhost:4100/");
    assert_eq!(command(None, own, Some("yarn dev"), false), Ok(Some("yarn dev".into())));
    assert_eq!(command(None, own, None, false), Ok(None), "not the file's address");
    assert_eq!(command(None, None, None, false), Ok(Some("yarn dev".into())), "the project's");
    let filed = testing.environments[0].url().unwrap() + "/entrar";
    let filed = Some(filed.as_str());
    assert_eq!(command(None, filed, None, false), Ok(Some("yarn dev".into())), "said again");
    assert_eq!(command(None, filed, None, true), Ok(None), "the app is already up");
    assert_eq!(command(Some("Homologação"), None, None, false), Ok(None));
    assert!(command(Some("Homologação"), None, Some("yarn dev"), false).is_err());
}
