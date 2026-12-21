//! The whole of it against real commands: small Python servers standing for
//! the tunnels.
#![cfg(unix)]

use std::time::Instant;

use super::*;

const MS: Duration = Duration::from_millis(1);

fn quick() -> run::Pace {
    run::Pace {
        start: MS * 4000,
        starting: MS * 50,
        up: MS * 100,
        again: MS * 50,
        steady: MS * 60_000,
        busy: MS * 50,
        waits: [MS * 50; 6],
        end: MS * 1000,
    }
}

fn keeper(dir: &Path) -> Arc<Keeper> {
    Keeper::new(dir.join("always-on"), quick(), false)
}

fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Listens on `port`, keeping what connects; ends by itself after `lives`
/// seconds.
fn server(port: u16, lives: f32) -> String {
    format!(
        "python3 -I -u -c 'import socket,time\ns=socket.create_server((\"127.0.0.1\",{port}))\n\
         s.settimeout(0.05)\nprint(\"opened\")\nend=time.time()+{lives}\nkept=[]\n\
         while time.time()<end:\n  try: kept.append(s.accept())\n  except OSError: pass'"
    )
}

fn wanted(name: &str, command: String, port: u16) -> Wanted {
    Wanted {
        id: None,
        name: name.into(),
        command,
        port,
        access: None,
    }
}

async fn until(keeper: &Keeper, id: &str, what: impl Fn(&State) -> bool) -> State {
    let started = Instant::now();
    loop {
        let state = keeper.listed(id).unwrap().state;
        if what(&state) {
            return state;
        }
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "{state:?}\n{:?}",
            keeper.lines(id)
        );
        tokio::time::sleep(MS * 20).await;
    }
}

fn up(state: &State) -> bool {
    matches!(state, State::Up { .. })
}

#[tokio::test]
async fn it_is_up_when_its_port_answers_and_ends_when_stopped() {
    let home = tempfile::tempdir().unwrap();
    let keeper = keeper(home.path());
    let port = free_port();
    let item = keeper
        .save(wanted(" Banco  de produção ", server(port, 60.0), port))
        .await
        .unwrap();
    assert_eq!(item.name, "Banco de produção");
    until(&keeper, &item.id, up).await;
    assert!(!probe::free(port));
    let door = home.path().join(format!("always-on-doors/{port}"));
    assert!(door.exists());
    assert!(keeper.lines(&item.id).unwrap().contains(&"opened".into()));
    let off = keeper.turn(&item.id, false).await.unwrap();
    assert_eq!(off.state, State::Off);
    assert!(probe::free(port), "nothing of it stays behind");
    assert!(!door.exists());
    // Off is remembered; what is on comes back with the machine.
    let again = self::keeper(home.path());
    again.start_kept().await;
    assert_eq!(again.listed(&item.id).unwrap().state, State::Off);
    again.turn(&item.id, true).await.unwrap();
    until(&again, &item.id, up).await;
    again.end_all().await;
    assert!(probe::free(port));
    let back = self::keeper(home.path());
    back.start_kept().await;
    until(&back, &item.id, up).await;
    back.remove(&item.id).await.unwrap();
    assert!(probe::free(port) && back.list().is_empty());
}

#[tokio::test]
async fn it_comes_back_when_the_command_ends() {
    let home = tempfile::tempdir().unwrap();
    let keeper = keeper(home.path());
    let port = free_port();
    let item = keeper
        .save(wanted("Fila", server(port, 1.0), port))
        .await
        .unwrap();
    until(&keeper, &item.id, up).await;
    until(&keeper, &item.id, |s| matches!(s, State::Retrying { .. })).await;
    until(&keeper, &item.id, up).await;
    let said = keeper.lines(&item.id).unwrap().join("\n");
    assert!(said.contains("O comando terminou (código 0)."), "{said}");
    keeper.remove(&item.id).await.unwrap();
}

#[tokio::test]
async fn a_living_command_with_a_dead_port_is_turned_on_again() {
    let home = tempfile::tempdir().unwrap();
    let keeper = keeper(home.path());
    let port = free_port();
    // Closes its port after a while and stays alive, as a tunnel that died
    // in silence.
    let command = format!("({}); sleep 600", server(port, 1.0));
    let item = keeper.save(wanted("Túnel", command, port)).await.unwrap();
    until(&keeper, &item.id, up).await;
    until(&keeper, &item.id, |s| matches!(s, State::Retrying { .. })).await;
    until(&keeper, &item.id, up).await;
    let said = keeper.lines(&item.id).unwrap().join("\n");
    assert!(said.contains(&format!("A porta {port} não respondeu.")));
    keeper.remove(&item.id).await.unwrap();
}

#[tokio::test]
async fn it_waits_for_a_port_another_program_has() {
    let home = tempfile::tempdir().unwrap();
    let keeper = keeper(home.path());
    let taken = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = taken.local_addr().unwrap().port();
    let question = |id: Option<String>| Question {
        id,
        command: format!("ssh -NL {port}:db:5432 x@y"),
        port: None,
    };
    assert_eq!(
        keeper.check(&question(None)).port_taken.as_deref(),
        Some("")
    );
    let item = keeper
        .save(wanted("Banco", server(port, 60.0), port))
        .await
        .unwrap();
    until(&keeper, &item.id, |s| *s == State::PortBusy).await;
    drop(taken);
    until(&keeper, &item.id, up).await;
    assert_eq!(
        keeper.check(&question(Some(item.id.clone()))).port_taken,
        None
    );
    // Another item cannot take it, even with this one off.
    keeper.turn(&item.id, false).await.unwrap();
    let refused = keeper
        .save(wanted("Outro", "sleep 1".into(), port))
        .await
        .unwrap_err();
    assert_eq!(refused, format!("Banco já usa a porta {port}."));
    keeper.remove(&item.id).await.unwrap();
}

#[tokio::test]
async fn it_stops_where_only_the_person_can_go_on() {
    let home = tempfile::tempdir().unwrap();
    let keeper = keeper(home.path());
    let port = free_port();
    let command = "programa-que-nao-existe --x".to_string();
    let item = keeper.save(wanted("X", command, port)).await.unwrap();
    let state = until(&keeper, &item.id, |s| matches!(s, State::Failed { .. })).await;
    assert_eq!(state.health(), Some(Health::NeedsPerson));
    // An AWS command without its access never runs.
    let aws = keeper
        .save(wanted(
            "Y",
            "aws --profile perfil-que-nao-existe ssm start-session".into(),
            free_port(),
        ))
        .await
        .unwrap();
    until(&keeper, &aws.id, |s| matches!(s, State::Key { .. })).await;
    assert!(keeper.lines(&aws.id).unwrap().is_empty());
}

#[tokio::test]
async fn a_command_without_a_profile_uses_the_one_that_was_chosen() {
    use dcc_infra::always_on::aws_profile::pasted;
    let home = tempfile::tempdir().unwrap();
    let keeper = keeper(home.path());
    let port = free_port();
    let command = format!("echo \"with $AWS_PROFILE\"\n{}", server(port, 60.0));
    let mut wanted = wanted("X", command, port);
    wanted.access = Some(pasted(Some("app"), "ID", "SECRET", None).unwrap());
    let item = keeper.save(wanted).await.unwrap();
    until(&keeper, &item.id, up).await;
    assert!(keeper.lines(&item.id).unwrap().contains(&"with app".into()));
    keeper.remove(&item.id).await.unwrap();
}
