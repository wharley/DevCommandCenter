//! The AWS access a command needs on the machine: one profile taken from
//! this computer's `~/.aws`, or a key the person pasted, as the two small
//! files the AWS CLI reads. Only that profile travels, never the others.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// How long the access lasts, which says how it is renewed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Lasts {
    /// A key that does not expire.
    #[default]
    Key,
    /// A temporary key: another has to be sent once it expires.
    Temporary,
    /// Signed in on the machine itself (IAM Identity Center).
    SignIn,
}

/// One profile, as the machine keeps it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Access {
    pub config: String,
    pub credentials: String,
    /// "Perfil app deste Mac", "Chave AKIA…WXYZ".
    pub label: String,
    pub lasts: Lasts,
    /// The profile to use where the command names none.
    pub profile: String,
}

/// Never its files: they are the secret.
impl std::fmt::Debug for Access {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Access")
            .field("label", &self.label)
            .field("lasts", &self.lasts)
            .finish_non_exhaustive()
    }
}

type Section = (String, Vec<(String, String)>);

fn sections(text: &str) -> Vec<Section> {
    let mut all: Vec<Section> = Vec::new();
    for line in text.lines() {
        // An indented line belongs to the setting above (`s3 =`): not ours.
        if line.starts_with([' ', '\t', '#', ';']) {
            continue;
        }
        let line = line.trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.split(']').next()) {
            let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
            all.push((name, Vec::new()));
        } else if let (Some((key, value)), Some((_, last))) = (line.split_once('='), all.last_mut())
        {
            last.push((key.trim().to_lowercase(), value.trim().to_string()));
        }
    }
    all
}

fn get<'a>(sections: &'a [Section], name: &str, key: &str) -> Option<&'a str> {
    sections
        .iter()
        .find(|(section, _)| section == name)?
        .1
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_str())
        .filter(|value| !value.is_empty())
}

fn header(profile: &str) -> String {
    if profile == "default" {
        "default".into()
    } else {
        format!("profile {profile}")
    }
}

struct Files {
    config: Vec<Section>,
    credentials: Vec<Section>,
}

impl Files {
    fn read(home: &Path) -> Self {
        let read = |name: &str| {
            sections(&std::fs::read_to_string(home.join(".aws").join(name)).unwrap_or_default())
        };
        Self {
            config: read("config"),
            credentials: read("credentials"),
        }
    }

    fn profiles(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .credentials
            .iter()
            .map(|(name, _)| name.clone())
            .chain(self.config.iter().filter_map(|(name, _)| {
                if name == "default" {
                    Some(name.clone())
                } else {
                    name.strip_prefix("profile ").map(str::to_string)
                }
            }))
            .collect();
        names.sort();
        names.dedup();
        names
    }

    /// A setting of a profile, from either file.
    fn get(&self, profile: &str, key: &str) -> Option<&str> {
        get(&self.credentials, profile, key).or_else(|| get(&self.config, &header(profile), key))
    }
}

/// The profiles of `~/.aws`, by name.
pub fn profiles(home: &Path) -> Vec<String> {
    Files::read(home).profiles()
}

/// Settings that go with a profile, besides its key.
const KEPT: [&str; 10] = [
    "region",
    "role_arn",
    "role_session_name",
    "external_id",
    "duration_seconds",
    "sso_start_url",
    "sso_region",
    "sso_account_id",
    "sso_role_name",
    "sso_registration_scopes",
];

/// `name` of this computer's `~/.aws`, with the profile it takes a role
/// from and its sign-in session.
pub fn copy(home: &Path, name: &str) -> Result<Access, String> {
    let files = Files::read(home);
    if !files.profiles().iter().any(|profile| profile == name) {
        return Err(format!("O perfil {name} não existe neste Mac."));
    }
    let (mut config, mut credentials) = (String::new(), String::new());
    let mut lasts = Lasts::Key;
    let mut sessions: Vec<String> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut next = Some(name.to_string());
    while let Some(profile) = next.take() {
        if seen.contains(&profile) || seen.len() == 5 {
            break;
        }
        for (key, why) in [
            ("credential_process", "usa um programa deste Mac"),
            ("credential_source", "usa o acesso do próprio Mac"),
            ("web_identity_token_file", "usa um arquivo deste Mac"),
            ("login_session", "usa o login do navegador deste Mac"),
            ("mfa_serial", "pede o código do celular a cada entrada"),
        ] {
            if files.get(&profile, key).is_some() {
                return Err(format!(
                    "O perfil {profile} {why} e não funciona em outra máquina. Cole uma chave."
                ));
            }
        }
        config.push_str(&format!("[{}]\n", header(&profile)));
        for key in KEPT {
            if let Some(value) = files.get(&profile, key) {
                config.push_str(&format!("{key} = {value}\n"));
            }
        }
        let source = files.get(&profile, "source_profile").map(str::to_string);
        if let Some(source) = &source {
            config.push_str(&format!("source_profile = {source}\n"));
        }
        let session = files.get(&profile, "sso_session").map(str::to_string);
        if let Some(session) = &session {
            config.push_str(&format!("sso_session = {session}\n"));
            sessions.push(session.clone());
        }
        let sso = session.is_some() || files.get(&profile, "sso_start_url").is_some();
        let key = files
            .get(&profile, "aws_access_key_id")
            .zip(files.get(&profile, "aws_secret_access_key"));
        if let Some((id, secret)) = key {
            credentials.push_str(&format!(
                "[{profile}]\naws_access_key_id = {id}\naws_secret_access_key = {secret}\n"
            ));
            if let Some(token) = files.get(&profile, "aws_session_token") {
                credentials.push_str(&format!("aws_session_token = {token}\n"));
                lasts = Lasts::Temporary;
            }
        } else if sso {
            lasts = Lasts::SignIn;
        } else if source.is_none() {
            return Err(format!(
                "O perfil {profile} não tem chave neste Mac. Cole uma chave."
            ));
        }
        seen.push(profile);
        next = source;
    }
    for session in sessions {
        let section = format!("sso-session {session}");
        config.push_str(&format!("[{section}]\n"));
        for key in ["sso_start_url", "sso_region", "sso_registration_scopes"] {
            if let Some(value) = get(&files.config, &section, key) {
                config.push_str(&format!("{key} = {value}\n"));
            }
        }
    }
    Ok(Access {
        config,
        credentials,
        label: format!("Perfil {name} deste Mac"),
        lasts,
        profile: name.to_string(),
    })
}

/// A key the person pasted, under the profile the command names.
pub fn pasted(
    profile: Option<&str>,
    id: &str,
    secret: &str,
    region: Option<&str>,
) -> Result<Access, String> {
    let (id, secret) = (id.trim(), secret.trim());
    let region = region.map(str::trim).filter(|region| !region.is_empty());
    let one_word = |text: &str| !text.is_empty() && !text.contains(char::is_whitespace);
    if !one_word(id) || !one_word(secret) || region.is_some_and(|region| !one_word(region)) {
        return Err("Cole a chave e o segredo, sem espaços.".into());
    }
    let profile = profile.unwrap_or("default");
    let mut config = format!("[{}]\n", header(profile));
    if let Some(region) = region {
        config.push_str(&format!("region = {region}\n"));
    }
    let tail: String = {
        let chars: Vec<char> = id.chars().collect();
        chars[chars.len().saturating_sub(4)..].iter().collect()
    };
    Ok(Access {
        config,
        credentials: format!(
            "[{profile}]\naws_access_key_id = {id}\naws_secret_access_key = {secret}\n"
        ),
        label: format!("Chave que termina em {tail}"),
        lasts: Lasts::Key,
        profile: profile.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> tempfile::TempDir {
        let home = tempfile::tempdir().unwrap();
        let aws = home.path().join(".aws");
        std::fs::create_dir(&aws).unwrap();
        std::fs::write(
            aws.join("config"),
            "[default]\nregion = us-east-1\n\n[profile app]\nregion = us-east-2\ns3 =\n  \
             max_concurrent_requests = 20\n[profile  dev]\nsso_session = org\nsso_account_id = 1\n\
             sso_role_name = Dev\n[sso-session org]\nsso_start_url = https://org.awsapps.com/start\n\
             sso_region = us-east-1\n[profile role]\nrole_arn = arn:aws:iam::1:role/x\n\
             source_profile = app\n[profile tool]\ncredential_process = /usr/local/bin/x\n",
        )
        .unwrap();
        std::fs::write(
            aws.join("credentials"),
            "[app]\naws_access_key_id = IDAPP\naws_secret_access_key = SECRETAPP\n[other]\n\
             aws_access_key_id = IDOTHER\naws_secret_access_key = SECRETOTHER\n\
             aws_session_token = TOKENOTHER\n",
        )
        .unwrap();
        home
    }

    #[test]
    fn only_the_chosen_profile_travels() {
        let home = home();
        assert_eq!(
            profiles(home.path()),
            ["app", "default", "dev", "other", "role", "tool"]
        );
        let app = copy(home.path(), "app").unwrap();
        assert_eq!(app.config, "[profile app]\nregion = us-east-2\n");
        assert!(app.credentials.contains("IDAPP") && !app.credentials.contains("OTHER"));
        assert_eq!(app.lasts, Lasts::Key);
        assert!(!format!("{app:?}").contains("SECRETAPP"));
        let other = copy(home.path(), "other").unwrap();
        assert_eq!(other.lasts, Lasts::Temporary);
    }

    #[test]
    fn a_role_brings_its_source_and_a_sign_in_brings_no_secret() {
        let home = home();
        let role = copy(home.path(), "role").unwrap();
        assert!(role.config.contains("source_profile = app"));
        assert!(role.credentials.contains("IDAPP"));
        let dev = copy(home.path(), "dev").unwrap();
        assert_eq!(dev.lasts, Lasts::SignIn);
        assert!(dev.credentials.is_empty());
        assert!(dev.config.contains("[profile dev]"));
        assert!(dev
            .config
            .contains("[sso-session org]\nsso_start_url = https://org"));
    }

    #[test]
    fn what_cannot_work_elsewhere_says_why() {
        let home = home();
        assert!(copy(home.path(), "tool").unwrap_err().contains("programa"));
        assert!(copy(home.path(), "default")
            .unwrap_err()
            .contains("não tem chave"));
        assert!(copy(home.path(), "nope")
            .unwrap_err()
            .contains("não existe"));
    }

    #[test]
    fn a_pasted_key_goes_under_the_commands_profile() {
        let key = pasted(
            Some("app"),
            " AKIAEXAMPLE1234 ",
            "s/e+c",
            Some("us-east-2"),
        )
        .unwrap();
        assert_eq!(key.config, "[profile app]\nregion = us-east-2\n");
        assert!(key
            .credentials
            .starts_with("[app]\naws_access_key_id = AKIAEXAMPLE1234\n"));
        assert_eq!(key.label, "Chave que termina em 1234");
        assert!(pasted(None, "A", "b\n[x]", None).is_err());
        assert!(pasted(None, "", "b", None).is_err());
    }
}
