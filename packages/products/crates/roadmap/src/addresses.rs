use crate::ids::{StepId, TreeId};

// The app's addresses on its origin: a tree and its steps, the owner's in the app and anyone else's on its share page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppOrigin(String);

impl AppOrigin {
    pub fn new(origin: &str) -> AppOrigin {
        AppOrigin(origin.trim_end_matches('/').to_owned())
    }

    pub fn text(&self) -> &str {
        &self.0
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
}

// The roadmap an address on the app's origin leads to, and the step of it where it names one. It says nothing of whose they are: a person may hold the address of another's, or another the address of theirs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoadmapAddress {
    tree: TreeId,
    step: Option<StepId>,
}

impl RoadmapAddress {
    // Far past any address we write. What is longer is not looked at.
    pub const MAX_BYTES: usize = 2_048;

    // As the web's router reads one: a route of the app's after the `#` counts before the path. A step that no roadmap could hold is left out, and its roadmap opens all the same. None of any other page, and of any other site.
    pub fn new(text: &str, origin: &AppOrigin) -> Option<RoadmapAddress> {
        if text.len() > RoadmapAddress::MAX_BYTES {
            return None;
        }
        let page = text.strip_prefix(origin.text())?;
        let (page, fragment) = page.split_once('#').unwrap_or((page, ""));
        let (path, _) = page.split_once('?').unwrap_or((page, ""));
        if !path.is_empty() && !path.starts_with('/') {
            return None;
        }

        let (route, query) = fragment.split_once('?').unwrap_or((fragment, ""));
        let tree = match route {
            "" => path.strip_prefix("/t/")?.trim_end_matches('/'),
            _ => route.strip_prefix("/app/")?,
        };

        Some(RoadmapAddress {
            tree: TreeId::new(tree).ok()?,
            step: RoadmapAddress::parsed_step(query),
        })
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn step(&self) -> Option<&StepId> {
        self.step.as_ref()
    }

    // The first `step` of a query, decoded as a browser decodes it: what is no escape stands as it is.
    fn parsed_step(query: &str) -> Option<StepId> {
        let mut pairs = query.split('&').filter_map(|pair| pair.split_once('='));
        let (_, encoded) = pairs.find(|(name, _)| *name == "step")?;

        let mut decoded = Vec::new();
        let mut left = encoded.as_bytes();
        while let [byte, rest @ ..] = left {
            let escaped = match left {
                [b'%', high, low, ..] => {
                    char::from(*high).to_digit(16).zip(char::from(*low).to_digit(16))
                }
                _ => None,
            };
            match escaped {
                Some((high, low)) => {
                    decoded.push((high * 16 + low) as u8);
                    left = &left[3..];
                }
                None => {
                    decoded.push(if *byte == b'+' { b' ' } else { *byte });
                    left = rest;
                }
            }
        }

        StepId::new(&String::from_utf8(decoded).ok()?).ok()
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
        ];

        assert_eq!(
            urls,
            [
                "https://app.example/#/app/t_0000000000000001",
                "https://app.example/t/t_0000000000000001",
                "https://app.example/#/app/t_0000000000000001?step=Big%20(task)%2F1%3F%C3%A9~",
                "https://app.example/t/t_0000000000000001#?step=Big%20(task)%2F1%3F%C3%A9~",
            ]
        );
    }

    #[test]
    fn a_pasted_address_names_a_roadmap_of_this_site_alone_whoever_wrote_it() {
        let origin = AppOrigin::new("https://app.example");
        let named = |text: &str| {
            let address = RoadmapAddress::new(text, &origin)?;
            let step = address.step().map_or("", StepId::as_str);
            Some(format!("{} {step}", address.tree().text()))
        };

        let named_ones = [
            "https://app.example/t/t_0000000000000001/",
            "https://app.example/t/t_0000000000000001?from=mail#?step=Big+task",
            "https://app.example/app/roadmap#/app/t_0000000000000001?other=1&step=100%",
            "https://app.example/t/t_0000000000000002#/app/t_0000000000000001",
            "https://app.example/t/t_0000000000000001#?step=%FF",
        ];
        assert_eq!(
            named_ones.map(named),
            [
                "t_0000000000000001 ",
                "t_0000000000000001 Big task",
                "t_0000000000000001 100%",
                "t_0000000000000001 ",
                "t_0000000000000001 ",
            ]
            .map(|named| Some(named.to_owned()))
        );

        let long = format!(
            "https://app.example/t/t_0000000000000001#?step={}",
            "a".repeat(2_048)
        );
        let others = [
            "",
            "t_0000000000000001",
            "http://app.example/t/t_0000000000000001",
            "https://app.example.evil.example/t/t_0000000000000001",
            "https://app.example@evil.example/t/t_0000000000000001",
            "https://app.example:81/t/t_0000000000000001",
            "https://app.example.evil.example/#/app/t_0000000000000001",
            "https://app.example@evil.example/#/app/t_0000000000000001",
            "https://app.example:81/#/app/t_0000000000000001",
            "https://app.example/t/t_000000000000000A",
            "https://app.example/t/t_0000000000000001/more",
            "https://app.example/t/t_0000000000000001#/browse",
            "https://app.example/gallery",
            &long,
        ];
        assert_eq!(others.map(named), [const { None }; 14]);
    }
}
