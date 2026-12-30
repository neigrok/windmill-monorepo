use domain::addresses::AppOrigin;
use domain::gallery::{Gallery, GalleryEntry};
use domain::records::Hue;

use crate::public::pages::shell::{HtmlContext, WebRoot};

// The gallery page's wall: one card for each listing of its first page, in the gallery's order.
pub struct WallCards<'a> {
    gallery: &'a Gallery,
    origin: &'a AppOrigin,
}

impl<'a> WallCards<'a> {
    pub fn new(gallery: &'a Gallery, origin: &'a AppOrigin) -> WallCards<'a> {
        WallCards { gallery, origin }
    }

    // None where nothing is listed, so the shell's own empty wall stands.
    pub fn markup(&self) -> Option<String> {
        let entries = self.gallery.entries();
        if entries.is_empty() {
            return None;
        }

        let cards: String = entries.into_iter().map(|entry| self.card(entry)).collect();
        Some(format!("{cards}\n      "))
    }

    pub fn card(&self, entry: GalleryEntry) -> String {
        let listing = entry.listing();
        let cover = listing.cover();
        let counts = cover.counts();
        let done = counts.done();
        let total = counts.total();
        let percent = match total {
            0 => 0,
            total => done * 100 / total,
        };

        let address = HtmlContext::Attribute.escaped(&self.origin.tree_url(listing.tree(), false));
        let card = HtmlContext::Attribute.escaped(&WebRoot::card_url(self.origin));
        let hue = WallCards::band_colour(cover.dominant_kind().unwrap_or(Hue::UNNAMED));
        let title = HtmlContext::Text.escaped(cover.title());

        let forks = match listing.ranking().forks() {
            0 => String::new(),
            1 => "<i class=\"sep\"></i><span class=\"forks\">forked 1 time</span>".to_owned(),
            count => {
                format!("<i class=\"sep\"></i><span class=\"forks\">forked {count} times</span>")
            }
        };
        let source = match entry.source_title() {
            None => String::new(),
            Some(source_title) => {
                let source_title = HtmlContext::Text.escaped(source_title);
                format!(
                    "<i class=\"sep\"></i><span class=\"from\">A fork of “{source_title}”</span>"
                )
            }
        };

        format!(
            "
        <a class=\"card\" href=\"{address}\">
          <span class=\"shot\"><img src=\"{card}\" alt=\"\" loading=\"lazy\" width=\"1200\" height=\"630\" /><i class=\"hue\" style=\"background:{hue}\"></i></span>
          <span class=\"body\">
            <span class=\"ct\">{title}</span>
            <span class=\"bar\"><i style=\"width:{percent}%\"></i></span>
            <span class=\"meta\"><span class=\"done\">{done}/{total} done</span>{forks}{source}</span>
          </span>
        </a>"
        )
    }

    // The colour a card's band shows for the kind most of its steps wear, as the app paints it.
    pub fn band_colour(hue: Hue) -> &'static str {
        match hue {
            Hue::Terracotta => "#BC6C42",
            Hue::Olive => "#7D8C43",
            Hue::Gold => "#C4972F",
            Hue::Brick => "#A84E35",
            Hue::Sky => "#5F8494",
            Hue::Plum => "#8D4F83",
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use domain::account::Counts;
    use domain::gallery::{Asker, Cover, GalleryAsk, Listing, Ranking};
    use domain::ids::{AccountId, TreeId};
    use domain::reads::heading::Heading;
    use domain::reads::reader::Reader;
    use domain::records::{Meta, Tree, Visibility};
    use domain::time::EpochMillis;

    use super::*;

    fn listing(tree: &str, cover: Cover, forks: usize, source: Option<TreeId>) -> Listing {
        Listing::new(
            TreeId::new(tree).unwrap(),
            AccountId::new("John Doe"),
            cover,
            Ranking::new(forks, EpochMillis::new(1000)),
            source,
            Visibility::Public,
        )
    }

    fn gallery(listed: Vec<Listing>) -> Gallery {
        let source_meta = Meta::new("Jane's \"best\" <plan> & more".to_owned())
            .with_visibility(Visibility::Public)
            .with_reach(Visibility::Public);
        let source = Heading::new(
            AccountId::new("Jane Doe"),
            Tree::new(TreeId::new("t_0000000000000009").unwrap(), None),
            source_meta,
        );
        let asker = Asker::new(Reader::Anonymous, BTreeSet::new());
        let count = listed.len();

        Gallery::new(listed, GalleryAsk::first_page().limit(), count, asker)
            .with_sources(vec![source])
    }

    #[test]
    fn each_listing_is_a_card_linking_its_share_page_over_the_site_s_card_its_text_escaped() {
        let origin = AppOrigin::new("https://windmill.example");
        let source = TreeId::new("t_0000000000000009").unwrap();
        let fork_cover = Cover::new(
            "Big <plan> & \"John's\" steps".to_owned(),
            Counts::new(1, 3),
            Some(Hue::Sky),
        );
        let original_cover = Cover::new("Small plan".to_owned(), Counts::new(0, 0), None);
        let gallery = gallery(vec![
            listing("t_0000000000000001", fork_cover, 1, Some(source)),
            listing("t_0000000000000002", original_cover, 0, None),
        ]);

        let markup = WallCards::new(&gallery, &origin).markup();

        assert_eq!(
            markup.unwrap(),
            r#"
        <a class="card" href="https://windmill.example/t/t_0000000000000001">
          <span class="shot"><img src="https://windmill.example/og-image.png" alt="" loading="lazy" width="1200" height="630" /><i class="hue" style="background:#5F8494"></i></span>
          <span class="body">
            <span class="ct">Big &lt;plan&gt; &amp; "John's" steps</span>
            <span class="bar"><i style="width:33%"></i></span>
            <span class="meta"><span class="done">1/3 done</span><i class="sep"></i><span class="forks">forked 1 time</span><i class="sep"></i><span class="from">A fork of “Jane's "best" &lt;plan&gt; &amp; more”</span></span>
          </span>
        </a>
        <a class="card" href="https://windmill.example/t/t_0000000000000002">
          <span class="shot"><img src="https://windmill.example/og-image.png" alt="" loading="lazy" width="1200" height="630" /><i class="hue" style="background:#BC6C42"></i></span>
          <span class="body">
            <span class="ct">Small plan</span>
            <span class="bar"><i style="width:0%"></i></span>
            <span class="meta"><span class="done">0/0 done</span></span>
          </span>
        </a>
      "#
        );
    }

    #[test]
    fn an_empty_gallery_has_no_cards_so_the_shell_s_own_empty_wall_stands() {
        let origin = AppOrigin::new("https://windmill.example");
        let gallery = gallery(vec![]);

        let markup = WallCards::new(&gallery, &origin).markup();

        assert_eq!(markup, None);
    }
}
