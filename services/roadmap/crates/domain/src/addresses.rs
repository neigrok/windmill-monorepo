use crate::ids::{StepId, TreeId};

// The app's addresses on its origin: a tree and its steps, the owner's in the app and anyone else's on its share page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppOrigin(String);

impl AppOrigin {
    // The site's own picture in the web root, which every share page and gallery card shows.
    pub const CARD_PATH: &str = "/og-image.png";

    pub fn new(origin: &str) -> AppOrigin {
        AppOrigin(origin.trim_end_matches('/').to_owned())
    }

    pub fn tree_url(&self, tree: TreeId, owned: bool) -> String {
        match owned {
            true => format!("{}/#/app/{}", self.0, tree.text()),
            false => format!("{}/t/{}", self.0, tree.text()),
        }
    }

    // The step's id as encodeURIComponent writes it, which the web's router decodes.
    pub fn step_url(&self, tree: TreeId, owned: bool, step: &StepId) -> String {
        let mut encoded = String::new();
        for byte in step.as_str().bytes() {
            match byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
                true => encoded.push(char::from(byte)),
                false => encoded.push_str(&format!("%{byte:02X}")),
            }
        }

        let separator = match owned {
            true => "?",
            false => "#?",
        };
        format!("{}{separator}step={encoded}", self.tree_url(tree, owned))
    }

    pub fn card_url(&self) -> String {
        format!("{}{}", self.0, AppOrigin::CARD_PATH)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_owner_is_linked_into_the_app_and_anyone_else_to_the_share_page_with_the_step_encoded() {
        let origin = AppOrigin::new("https://app.example/");
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let step = StepId::new("Big (task)/1?é~").unwrap();

        let urls = [
            origin.tree_url(tree, true),
            origin.tree_url(tree, false),
            origin.step_url(tree, true, &step),
            origin.step_url(tree, false, &step),
            origin.card_url(),
        ];

        assert_eq!(
            urls,
            [
                "https://app.example/#/app/t_0000000000000001",
                "https://app.example/t/t_0000000000000001",
                "https://app.example/#/app/t_0000000000000001?step=Big%20(task)%2F1%3F%C3%A9~",
                "https://app.example/t/t_0000000000000001#?step=Big%20(task)%2F1%3F%C3%A9~",
                "https://app.example/og-image.png",
            ]
        );
    }
}
