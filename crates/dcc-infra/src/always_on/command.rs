//! What a pasted terminal command says of itself: the port it opens here,
//! what is on the other side, and the AWS profile it signs in with. Read
//! while it is typed (the app) and before it runs (the machine).

use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Read {
    /// The port it opens here, and where that number is in the text.
    pub port: Option<(u16, Range<usize>)>,
    /// The port on the other side of a tunnel (5432 is a Postgres).
    pub remote_port: Option<u16>,
    /// It runs the AWS CLI.
    pub aws: bool,
    /// The AWS profile it names, by `--profile` or `AWS_PROFILE=`.
    pub profile: Option<String>,
    /// It says its AWS region.
    pub region: bool,
    /// It carries an AWS key in its own text.
    pub own_key: bool,
    /// The first program it runs.
    pub program: Option<String>,
}

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a fixed pattern")
}

/// Where a command says the port it opens, the surest first: the port here
/// is the first group, the other side's the second.
static PORTS: LazyLock<[Regex; 6]> = LazyLock::new(|| {
    [
        // AWS SSM: `{"localPortNumber":["5544"]}` or `localPortNumber=5544`.
        regex(r#"localPortNumber[\\"'\s]*[:=][\\"'\s\[]*(\d{1,5})\b"#),
        // `ssh -L [bind:]5544:host:5432`.
        regex(r"\s-[A-Za-z]*L\s*(?:[\w.*-]+:)?(\d{1,5}):[^\s:]+:(\d{1,5})\b"),
        // `kubectl port-forward x 5544:5432`.
        regex(r"port-forward\b[^\n;|&]*?\s(\d{1,5}):(\d{1,5})\b"),
        regex(r"--(?:local-)?port[=\s]+(\d{1,5})\b"),
        regex(r"\bPORT=(\d{1,5})\b"),
        regex(r"(?:localhost|127\.0\.0\.1):(\d{1,5})\b"),
    ]
});
static REMOTE: LazyLock<Regex> =
    LazyLock::new(|| regex(r#"\bportNumber[\\"'\s]*[:=][\\"'\s\[]*(\d{1,5})\b"#));
static AWS: LazyLock<Regex> = LazyLock::new(|| regex(r"(?:^|[\s;&|(`])(?:[^\s;&|(`]*/)?aws\s"));
static PROFILE: LazyLock<Regex> =
    LazyLock::new(|| regex(r#"(?:--profile[=\s]+|\bAWS_(?:DEFAULT_)?PROFILE=)["']?([^\s"';&|]+)"#));
static REGION: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?:--region[=\s]+|\bAWS_(?:DEFAULT_)?REGION=)\S"));
static ASSIGNMENT: LazyLock<Regex> = LazyLock::new(|| regex(r"^[A-Za-z_][A-Za-z0-9_]*="));

fn port(text: &str) -> Option<u16> {
    text.parse().ok().filter(|port| *port > 0)
}

pub fn read(command: &str) -> Read {
    let mut read = Read {
        aws: AWS.is_match(command),
        profile: PROFILE
            .captures(command)
            .map(|found| found[1].to_string())
            .filter(|name| !name.contains('$')),
        region: REGION.is_match(command),
        own_key: command.contains("AWS_ACCESS_KEY_ID="),
        program: command
            .split_whitespace()
            .find(|word| !ASSIGNMENT.is_match(word) && !matches!(*word, "nohup" | "exec" | "env"))
            .map(|word| word.trim_matches(['"', '\'']).to_string())
            // Not a plain program name: the shell sorts it out.
            .filter(|word| !word.is_empty() && !word.contains(['$', '`', '(', '{', '[', ';'])),
        ..Read::default()
    };
    for pattern in PORTS.iter() {
        let Some(found) = pattern.captures(command) else {
            continue;
        };
        let here = found.get(1).expect("the port's group");
        if let Some(number) = port(here.as_str()) {
            read.port = Some((number, here.range()));
            read.remote_port = found.get(2).and_then(|there| port(there.as_str()));
            break;
        }
    }
    if let Some(found) = REMOTE.captures(command) {
        read.remote_port = port(&found[1]);
    }
    read
}

/// The command opening `port` instead, when it says which one it opens.
pub fn with_port(command: &str, port: u16) -> String {
    match read(command).port {
        Some((now, at)) if now != port => {
            format!("{}{port}{}", &command[..at.start], &command[at.end..])
        }
        _ => command.to_string(),
    }
}

/// The command as it runs here: in the foreground, whatever it was pasted
/// with (`… &` would leave nothing to watch).
pub fn foreground(command: &str) -> String {
    let command = command.trim();
    match command.strip_suffix('&') {
        Some(rest) if !rest.ends_with('&') => rest.trim_end().to_string(),
        _ => command.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SSM: &str = r#"AWS_PROFILE=app AWS_REGION=us-east-2 aws ssm start-session \
  --target i-0abc \
  --document-name AWS-StartPortForwardingSessionToRemoteHost \
  --parameters '{"host":["db.example.com"],"portNumber":["5432"],"localPortNumber":["5544"]}'"#;

    #[test]
    fn an_ssm_tunnel_says_its_ports_and_its_profile() {
        let read = read(SSM);
        assert_eq!(read.port.as_ref().map(|(port, _)| *port), Some(5544));
        assert_eq!(read.remote_port, Some(5432));
        assert!(read.aws && read.region && !read.own_key);
        assert_eq!(read.profile.as_deref(), Some("app"));
        assert_eq!(read.program.as_deref(), Some("aws"));
        let moved = with_port(SSM, 5546);
        assert!(moved.contains(r#""localPortNumber":["5546"]"#));
        assert!(moved.contains(r#""portNumber":["5432"]"#));
        assert_eq!(with_port(SSM, 5544), SSM);
    }

    #[test]
    fn the_other_ways_a_command_says_its_port() {
        for (command, here, there) in [
            (
                r#"aws ssm start-session --parameters "{\"portNumber\":[\"3306\"],\"localPortNumber\":[\"3307\"]}""#,
                Some(3307),
                Some(3306),
            ),
            (
                "aws ssm start-session --parameters portNumber=5432,localPortNumber=5544",
                Some(5544),
                Some(5432),
            ),
            (
                "ssh -N -L 5544:db.internal:5432 dev@bastion",
                Some(5544),
                Some(5432),
            ),
            (
                "ssh -NL 127.0.0.1:5544:db:5432 dev@bastion",
                Some(5544),
                Some(5432),
            ),
            (
                "kubectl -n x port-forward svc/db 5544:5432",
                Some(5544),
                Some(5432),
            ),
            ("cloud-sql-proxy --port 5544 proj:reg:db", Some(5544), None),
            ("PORT=4000 npm run dev", Some(4000), None),
            ("npm run dev", None, None),
            (
                r#"aws ssm start-session --parameters '{"localPortNumber":["0"]}'"#,
                None,
                None,
            ),
            (
                r#"aws ssm start-session --parameters '{"localPortNumber":["$PORT"]}'"#,
                None,
                None,
            ),
        ] {
            let read = read(command);
            assert_eq!(read.port.map(|(port, _)| port), here, "{command}");
            assert_eq!(read.remote_port, there, "{command}");
        }
    }

    #[test]
    fn only_a_command_that_runs_aws_needs_it() {
        assert!(read("/opt/homebrew/bin/aws ssm start-session").aws);
        assert!(!read("ssh -L 1:aws.example.com:2 dev@aws").aws);
        assert!(!read("./awsome run").aws);
        assert_eq!(
            read("aws --profile \"dev x\" ssm").profile.as_deref(),
            Some("dev")
        );
        assert_eq!(read("aws --profile $P ssm").profile, None);
        assert_eq!(
            read("env FOO=1 nohup redis-server").program.as_deref(),
            Some("redis-server")
        );
    }

    #[test]
    fn it_never_runs_in_the_background() {
        assert_eq!(foreground(" redis-server & "), "redis-server");
        assert_eq!(foreground("a && b"), "a && b");
    }
}
