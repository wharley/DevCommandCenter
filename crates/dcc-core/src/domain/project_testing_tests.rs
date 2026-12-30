use super::*;

fn testing() -> ProjectTesting {
    ProjectTesting {
        environments: vec![
            TestEnvironment {
                name: "Local".into(),
                address: TestAddress::Local {
                    command: "yarn dev".into(),
                    port: 3000,
                },
                production: false,
            },
            TestEnvironment {
                name: "Homologação".into(),
                address: TestAddress::Deploy {
                    environment: "Preview".into(),
                },
                production: false,
            },
            TestEnvironment {
                name: "Produção".into(),
                address: TestAddress::Url {
                    url: "https://loja-exemplo.com".into(),
                },
                production: true,
            },
        ],
        accounts: vec!["Lojista de teste".into()],
        flows: vec![TestFlow {
            name: "Comprar com cartão".into(),
            environment: "Homologação".into(),
            when_changed: vec!["src/checkout/**".into(), "src/payments/**".into()],
            steps: vec![
                "Colocar um produto no carrinho.".into(),
                "Pagar: 3 parcelas.".into(),
            ],
        }],
        never: vec!["Usar cartão real.".into()],
        notes: "## Banco\n\nRode `yarn seed` antes.".into(),
    }
}

#[test]
fn it_survives_its_file() {
    let testing = testing();
    assert_eq!(parse(&render(&testing)), testing);
    assert_eq!(render(&parse(&render(&testing))), render(&testing));
}

#[test]
fn a_file_written_by_hand_is_read_and_keeps_what_is_not_ours() {
    let raw = "# How to test this project\r\n\r\nFale com o time.\r\n\r\n## environment: Local\r\n* Start: `npm start`\r\n* Port: 5173\r\n\r\n## Flow: Entrar\r\n1) Abrir /login\r\n2) Entrar\r\n\r\n## Dicas\r\n```\r\n## Never\r\n```\r\n";
    let testing = parse(raw);
    assert_eq!(
        testing.environments[0].address,
        TestAddress::Local {
            command: "npm start".into(),
            port: 5173
        }
    );
    assert_eq!(testing.flows[0].steps, ["Abrir /login", "Entrar"]);
    assert!(testing.never.is_empty(), "a heading in a code block is text");
    assert!(testing.notes.starts_with("Fale com o time."));
    assert!(testing.notes.contains("## Dicas\n\n```\n## Never\n```"));
    assert_eq!(parse(&render(&testing)), testing);
    assert!(parse("").is_empty());
}

#[test]
fn an_edit_touches_only_its_item() {
    let mut all = testing();
    all.apply(TestingChange::SaveEnvironment {
        previous: "homologação".into(),
        environment: TestEnvironment {
            name: " Staging ".into(),
            address: TestAddress::Url {
                url: "https://staging.loja-exemplo.com".into(),
            },
            production: false,
        },
    })
    .unwrap();
    assert_eq!(all.environments[1].name, "Staging");
    assert_eq!(all.flows[0].environment, "Staging", "the flow follows");
    all.apply(TestingChange::DeleteEnvironment {
        name: "Staging".into(),
    })
    .unwrap();
    assert_eq!(all.flows[0].environment, "");
    all.apply(TestingChange::SaveNever {
        never: vec![" ".into(), "Apagar dados.".into()],
    })
    .unwrap();
    assert_eq!(all.never, ["Apagar dados."]);
    assert_eq!(all.notes, testing().notes);
}

#[test]
fn a_bad_item_is_refused_and_changes_nothing() {
    let mut all = testing();
    let flow = |name: &str, steps: &[&str]| TestingChange::SaveFlow {
        previous: String::new(),
        flow: TestFlow {
            name: name.into(),
            steps: steps.iter().map(|step| step.to_string()).collect(),
            ..Default::default()
        },
    };
    assert!(all.apply(flow("comprar com CARTÃO", &["x"])).is_err());
    assert!(all.apply(flow(" ", &["x"])).is_err());
    assert!(all.apply(flow("Outro", &[" "])).is_err());
    for address in [
        TestAddress::Url {
            url: "http://loja-exemplo.com".into(),
        },
        TestAddress::Local {
            command: String::new(),
            port: 0,
        },
    ] {
        let change = TestingChange::SaveEnvironment {
            previous: String::new(),
            environment: TestEnvironment {
                name: "Novo".into(),
                address,
                production: false,
            },
        };
        assert!(all.apply(change).is_err());
    }
    assert_eq!(all, testing());
}

#[test]
fn the_block_points_at_the_file_and_never_at_an_account() {
    let block = render_block(&testing());
    assert!(block.contains("dcc_test_start"));
    assert!(block.contains("- Comprar com cartão: when `src/checkout/**`, `src/payments/**` changes"));
    assert!(block.contains("- Usar cartão real."));
    assert!(!block.contains("Lojista"));
    assert!(!block.contains("Pagar: 3 parcelas"), "steps come later");
    assert_eq!(render_block(&ProjectTesting::default()), "");
}
