//! The projects as one choice each, for the pickers that name a project
//! (an agent's "Projetos").

/// One choice per project (a project can have several checkouts), named
/// after its first one, in the given order: `(project id, display name)`.
pub fn project_names<'a>(
    checkouts: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Vec<(String, String)> {
    let mut names: Vec<(String, String)> = Vec::new();
    for (project, name) in checkouts {
        if !names.iter().any(|(id, _)| id == project) {
            names.push((project.to_string(), name.to_string()));
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_is_named_after_its_first_checkout() {
        let names = project_names([("p", "Loja"), ("q", "Site"), ("p", "Loja (2)")]);
        assert_eq!(
            names,
            [
                ("p".to_string(), "Loja".to_string()),
                ("q".to_string(), "Site".to_string())
            ]
        );
    }
}
