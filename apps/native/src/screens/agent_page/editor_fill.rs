//! "Usar um modelo" on "Novo agente" (Synara #2661, `fillMateIdentity`):
//! a template fills only what the person has not changed, and "Em branco"
//! takes back only what a template put. `filled` is what the blank form or
//! the last template put in each field: a field still equal to it takes the
//! next value; a field the person changed keeps theirs. Who the agent is —
//! name, "O que faz", instructions, what a call asks first and the mascot —
//! is a template's; projects, "Roda em" and "Trabalho novo" never are.

use dcc_core::domain::agent::AgentAvatar;

/// What a template fills.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Identity {
    pub name: String,
    pub role: String,
    pub extra: String,
    pub kickoff: String,
    pub avatar: Option<AgentAvatar>,
}

/// A field of [`Identity`], for the "do modelo" mark.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Part {
    Name,
    Role,
    Extra,
}

fn same_look(left: &Option<AgentAvatar>, right: &Option<AgentAvatar>) -> bool {
    match (left, right) {
        (Some(left), Some(right)) => left.shape == right.shape && left.color == right.color,
        (None, None) => true,
        _ => false,
    }
}

/// The form after `next` is picked, and what is filled now (for the next
/// pick). `form` is the form as it stands.
pub(crate) fn fill(form: &Identity, filled: &Identity, next: &Identity) -> (Identity, Identity) {
    let text = |now: &String, put: &String, new: &String| -> (String, String) {
        if now.trim() == put.trim() {
            (new.clone(), new.clone())
        } else {
            (now.clone(), put.clone())
        }
    };
    let (name, name_put) = text(&form.name, &filled.name, &next.name);
    let (role, role_put) = text(&form.role, &filled.role, &next.role);
    let (extra, extra_put) = text(&form.extra, &filled.extra, &next.extra);
    let (kickoff, kickoff_put) = text(&form.kickoff, &filled.kickoff, &next.kickoff);
    let (avatar, avatar_put) = if same_look(&form.avatar, &filled.avatar) {
        (next.avatar.clone(), next.avatar.clone())
    } else {
        (form.avatar.clone(), filled.avatar.clone())
    };
    (
        Identity {
            name,
            role,
            extra,
            kickoff,
            avatar,
        },
        Identity {
            name: name_put,
            role: role_put,
            extra: extra_put,
            kickoff: kickoff_put,
            avatar: avatar_put,
        },
    )
}

/// Whether `part` shows "do modelo": it holds what a template put there.
pub(crate) fn from_template(
    form: &Identity,
    filled: &Identity,
    blank: &Identity,
    part: Part,
) -> bool {
    let pick = |identity: &Identity| -> String {
        match part {
            Part::Name => identity.name.trim().to_string(),
            Part::Role => identity.role.trim().to_string(),
            Part::Extra => identity.extra.trim().to_string(),
        }
    };
    let (now, put) = (pick(form), pick(filled));
    !put.is_empty() && now == put && put != pick(blank)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(shape: &str, color: &str) -> Option<AgentAvatar> {
        Some(AgentAvatar {
            color: color.into(),
            arms: 4,
            eyes: "round".into(),
            shape: shape.into(),
            accessory: "none".into(),
        })
    }

    fn template(name: &str, role: &str, shape: &str) -> Identity {
        Identity {
            name: name.into(),
            role: role.into(),
            extra: format!("{name} guidance"),
            kickoff: String::new(),
            avatar: look(shape, "green"),
        }
    }

    #[test]
    fn a_template_fills_only_what_the_person_left_alone() {
        let blank = Identity {
            avatar: look("octopus", "blue"),
            ..Default::default()
        };
        // The person typed a name first.
        let form = Identity {
            name: "Checkout".into(),
            ..blank.clone()
        };
        let backend = template("Backend", "APIs e banco", "block");
        let (form, filled) = fill(&form, &blank, &backend);
        assert_eq!(form.name, "Checkout");
        assert_eq!(form.role, "APIs e banco");
        assert_eq!(form.avatar, backend.avatar);
        assert!(!from_template(&form, &filled, &blank, Part::Name));
        assert!(from_template(&form, &filled, &blank, Part::Role));
        // Another template: what the first put moves, the name stays.
        let front = template("Frontend", "Telas e CSS", "drop");
        let (form, filled) = fill(&form, &filled, &front);
        assert_eq!(form.name, "Checkout");
        assert_eq!(form.role, "Telas e CSS");
        assert_eq!(form.extra, "Frontend guidance");
        // The person rewrites the instructions; "Em branco" takes back the
        // rest and leaves theirs.
        let form = Identity {
            extra: "Só React.".into(),
            ..form
        };
        let (form, filled) = fill(&form, &filled, &blank);
        assert_eq!(form.name, "Checkout");
        assert_eq!(form.role, "");
        assert_eq!(form.extra, "Só React.");
        assert_eq!(form.avatar, blank.avatar);
        assert!(!from_template(&form, &filled, &blank, Part::Extra));
    }

    #[test]
    fn a_mascot_picked_by_hand_stays() {
        let blank = Identity {
            avatar: look("octopus", "blue"),
            ..Default::default()
        };
        let form = Identity {
            avatar: look("cat", "red"),
            ..blank.clone()
        };
        let (form, _) = fill(&form, &blank, &template("QA", "Testes", "ghost"));
        assert_eq!(form.avatar, look("cat", "red"));
        assert_eq!(form.name, "QA");
    }
}
