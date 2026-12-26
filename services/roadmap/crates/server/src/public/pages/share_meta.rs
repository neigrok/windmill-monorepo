use product_roadmap::addresses::AppOrigin;
use product_roadmap::reads::share::{Lineage, SharedRoadmap};

use crate::public::pages::shell::{HtmlContext, WebRoot};

// What a shared roadmap's page tells an unfurl and a crawler: its title and lineage, its address and the site's card.
pub struct ShareMeta<'a> {
    shared: &'a SharedRoadmap,
    origin: &'a AppOrigin,
}

impl<'a> ShareMeta<'a> {
    pub const UNTITLED: &str = "Untitled tree";

    pub fn new(shared: &'a SharedRoadmap, origin: &'a AppOrigin) -> ShareMeta<'a> {
        ShareMeta { shared, origin }
    }

    pub fn title(&self) -> &str {
        match self.shared.title() {
            "" => ShareMeta::UNTITLED,
            title => title,
        }
    }

    // One sentence: where the roadmap came from, how many steps it has, and how often it was forked.
    pub fn description(&self) -> String {
        let steps = match self.shared.steps() {
            1 => "1 step.".to_owned(),
            count => format!("{count} steps."),
        };
        let lineage = match self.shared.lineage() {
            Lineage::Original => format!("A Windmill skill tree — {steps}"),
            Lineage::Forked { source_title: None } => {
                format!("A forked Windmill skill tree — {steps}")
            }
            Lineage::Forked {
                source_title: Some(source),
            } => format!("A fork of “{source}” — {steps}"),
        };

        match self.shared.forks() {
            0 => lineage,
            1 => format!("{lineage} Forked 1 time."),
            count => format!("{lineage} Forked {count} times."),
        }
    }

    // The meta spliced between index.html's markers, each value escaped for where it lands.
    pub fn markup(&self) -> String {
        let title_text = HtmlContext::Text.escaped(self.title());
        let title = HtmlContext::Attribute.escaped(self.title());
        let description = HtmlContext::Attribute.escaped(&self.description());
        let address =
            HtmlContext::Attribute.escaped(&self.origin.tree_url(self.shared.tree(), false));
        let card = HtmlContext::Attribute.escaped(&WebRoot::card_url(self.origin));

        format!(
            "
    <title>{title_text} — Windmill</title>
    <meta name=\"description\" content=\"{description}\" />

    <link rel=\"canonical\" href=\"{address}\" />
    <meta name=\"robots\" content=\"index, follow, max-image-preview:large\" />

    <meta property=\"og:type\" content=\"website\" />
    <meta property=\"og:site_name\" content=\"Windmill\" />
    <meta property=\"og:title\" content=\"{title}\" />
    <meta property=\"og:description\" content=\"{description}\" />
    <meta property=\"og:url\" content=\"{address}\" />
    <meta property=\"og:image\" content=\"{card}\" />
    <meta property=\"og:image:type\" content=\"image/png\" />
    <meta property=\"og:image:width\" content=\"1200\" />
    <meta property=\"og:image:height\" content=\"630\" />
    <meta property=\"og:locale\" content=\"en_US\" />

    <meta name=\"twitter:card\" content=\"summary_large_image\" />
    <meta name=\"twitter:title\" content=\"{title}\" />
    <meta name=\"twitter:description\" content=\"{description}\" />
    <meta name=\"twitter:image\" content=\"{card}\" />
    "
        )
    }
}

#[cfg(test)]
mod tests {
    use product_roadmap::account::Account;
    use product_roadmap::gallery::Source;
    use product_roadmap::ids::{AccountId, FracKey, StepId, TreeId};
    use product_roadmap::records::{Meta, Step, Tree, Visibility};
    use product_roadmap::roadmap::Roadmap;
    use product_roadmap::time::RecordStamp;

    use super::*;

    fn public(title: &str) -> Meta {
        Meta::new(title.to_owned())
            .with_visibility(Visibility::Public)
            .with_reach(Visibility::Public)
    }

    fn shared(meta: Meta, steps: usize, forks: usize) -> SharedRoadmap {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let source = Source::new(
            Tree::new(TreeId::new("t_0000000000000009").unwrap(), None),
            public("Jane's \"best\" <plan> & more"),
        );
        let steps = ["Alpha", "Bravo", "Charlie"][..steps]
            .iter()
            .map(|label| {
                Step::new(StepId::new(label).unwrap(), RecordStamp::Unstamped)
                    .with_ord(FracKey::new(label))
            })
            .collect();

        let roadmap =
            Roadmap::new(tree, Some(meta), steps, vec![], vec![], vec![], vec![]).unwrap();
        let account = Account::new(
            AccountId::new("John Doe"),
            vec![Tree::new(tree, None)],
            vec![roadmap],
        )
        .unwrap();

        SharedRoadmap::new(&account, tree, forks, &[source]).unwrap()
    }

    #[test]
    fn the_meta_names_the_roadmap_its_address_and_the_site_s_card_each_value_escaped_for_where_it_lands()
     {
        let origin = AppOrigin::new("https://windmill.example/");
        let source = TreeId::new("t_0000000000000009").unwrap();
        let meta = public("Big <plan> & \"John's\" steps").with_forked_from(Some(source));
        let shared = shared(meta, 3, 2);

        let markup = ShareMeta::new(&shared, &origin).markup();

        assert_eq!(
            markup,
            r#"
    <title>Big &lt;plan&gt; &amp; "John's" steps — Windmill</title>
    <meta name="description" content="A fork of “Jane&#39;s &quot;best&quot; &lt;plan&gt; &amp; more” — 3 steps. Forked 2 times." />

    <link rel="canonical" href="https://windmill.example/t/t_0000000000000001" />
    <meta name="robots" content="index, follow, max-image-preview:large" />

    <meta property="og:type" content="website" />
    <meta property="og:site_name" content="Windmill" />
    <meta property="og:title" content="Big &lt;plan&gt; &amp; &quot;John&#39;s&quot; steps" />
    <meta property="og:description" content="A fork of “Jane&#39;s &quot;best&quot; &lt;plan&gt; &amp; more” — 3 steps. Forked 2 times." />
    <meta property="og:url" content="https://windmill.example/t/t_0000000000000001" />
    <meta property="og:image" content="https://windmill.example/og-image.png" />
    <meta property="og:image:type" content="image/png" />
    <meta property="og:image:width" content="1200" />
    <meta property="og:image:height" content="630" />
    <meta property="og:locale" content="en_US" />

    <meta name="twitter:card" content="summary_large_image" />
    <meta name="twitter:title" content="Big &lt;plan&gt; &amp; &quot;John&#39;s&quot; steps" />
    <meta name="twitter:description" content="A fork of “Jane&#39;s &quot;best&quot; &lt;plan&gt; &amp; more” — 3 steps. Forked 2 times." />
    <meta name="twitter:image" content="https://windmill.example/og-image.png" />
    "#
        );
    }

    #[test]
    fn the_title_and_description_tell_what_the_roadmap_is_how_many_steps_it_has_and_how_often_it_was_forked()
     {
        let origin = AppOrigin::new("https://windmill.example");
        let named_source = Some(TreeId::new("t_0000000000000009").unwrap());
        let unnamed_source = Some(TreeId::new("t_0000000000000008").unwrap());
        let roadmaps = [
            shared(public("Big plan"), 1, 0),
            shared(public(""), 3, 1),
            shared(public("Copied plan").with_forked_from(unnamed_source), 0, 2),
            shared(public("Copied plan").with_forked_from(named_source), 2, 0),
        ];

        let told = roadmaps.each_ref().map(|shared| {
            let meta = ShareMeta::new(shared, &origin);
            (meta.title().to_owned(), meta.description())
        });

        assert_eq!(
            told.map(|(title, description)| format!("{title} | {description}")),
            [
                "Big plan | A Windmill skill tree — 1 step.",
                "Untitled tree | A Windmill skill tree — 3 steps. Forked 1 time.",
                "Copied plan | A forked Windmill skill tree — 0 steps. Forked 2 times.",
                "Copied plan | A fork of “Jane's \"best\" <plan> & more” — 2 steps.",
            ]
        );
    }
}
