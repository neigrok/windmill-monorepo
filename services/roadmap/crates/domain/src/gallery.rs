use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use crate::account::{Account, Counts};
use crate::errors::AskError;
use crate::ids::{AccountId, TreeId};
use crate::reads::graph::FollowGraph;
use crate::reads::heading::Heading;
use crate::reads::legend::Legend;
use crate::reads::progress::Progress;
use crate::reads::reader::Reader;
use crate::records::{Hue, Life, LifeChange, Mark, Meta, Touched, Tree, Visibility};
use crate::time::EpochMillis;
use crate::values::PageLimit;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct OwnScopeEditedAt(EpochMillis);

impl OwnScopeEditedAt {
    pub fn new(at: EpochMillis) -> OwnScopeEditedAt {
        OwnScopeEditedAt(at)
    }

    pub fn at(self) -> EpochMillis {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unlisted {
    DeadRoot,
    Subtree,
    HouseAccount,
    Absent,
    BlankTitle,
    FewSteps { total: usize },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Exhibit {
    Listed(Listing),
    Unlisted(Unlisted),
}

impl Exhibit {
    pub const MIN_STEPS: usize = 3;
    pub const TITLE_BLANKS: [char; 4] = [' ', '\t', '\n', '\r'];

    pub fn new(
        account: &Account,
        root: TreeId,
        forks: usize,
        edited_at: OwnScopeEditedAt,
    ) -> Exhibit {
        let Some(tree) = account.tree(root).filter(|tree| tree.present()) else {
            return Exhibit::Unlisted(Unlisted::DeadRoot);
        };
        if tree.parent().is_some() {
            return Exhibit::Unlisted(Unlisted::Subtree);
        }
        if account.owner().is_house() {
            return Exhibit::Unlisted(Unlisted::HouseAccount);
        }

        let Some(roadmap) = account.roadmap(root) else {
            return Exhibit::Unlisted(Unlisted::Absent);
        };
        let Some(meta) = roadmap.meta() else {
            return Exhibit::Unlisted(Unlisted::BlankTitle);
        };
        if meta.title().trim_matches(&Exhibit::TITLE_BLANKS[..]).is_empty() {
            return Exhibit::Unlisted(Unlisted::BlankTitle);
        }

        let Some(counts) = account.counts(root) else {
            return Exhibit::Unlisted(Unlisted::Absent);
        };
        if counts.total() < Exhibit::MIN_STEPS {
            return Exhibit::Unlisted(Unlisted::FewSteps {
                total: counts.total(),
            });
        }

        let Some(progress) = Progress::new(account, root) else {
            return Exhibit::Unlisted(Unlisted::Absent);
        };

        let completed = account.completed_steps(root);
        let graph = FollowGraph::new(roadmap, &completed);
        let dominant_kind = Legend::new(roadmap).dominant_hue(&graph);

        let own_marks_at = roadmap
            .marks()
            .into_iter()
            .filter(|mark| account.followed_opening(root, mark.step()).is_none())
            .filter_map(Mark::recorded_at);
        let openings_completed_at = progress
            .completed()
            .iter()
            .filter(|dated| account.followed_opening(root, dated.step()).is_some())
            .filter_map(|dated| dated.at());
        let updated_at =
            own_marks_at.chain(openings_completed_at).fold(edited_at.at(), EpochMillis::max);

        let cover = Cover::new(meta.title().to_owned(), counts, dominant_kind);
        let ranking = Ranking::new(forks, updated_at);
        let listing = Listing::new(
            root,
            account.owner().clone(),
            cover,
            ranking,
            meta.forked_from(),
            meta.reach(),
        );

        Exhibit::Listed(listing)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cover {
    title: String,
    counts: Counts,
    dominant_kind: Option<Hue>,
}

impl Cover {
    pub fn new(title: String, counts: Counts, dominant_kind: Option<Hue>) -> Cover {
        Cover {
            title,
            counts,
            dominant_kind,
        }
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn counts(&self) -> Counts {
        self.counts
    }

    pub fn dominant_kind(&self) -> Option<Hue> {
        self.dominant_kind
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ranking {
    forks: usize,
    updated_at: EpochMillis,
}

impl Ranking {
    pub fn new(forks: usize, updated_at: EpochMillis) -> Ranking {
        Ranking { forks, updated_at }
    }

    pub fn forks(self) -> usize {
        self.forks
    }

    pub fn updated_at(self) -> EpochMillis {
        self.updated_at
    }

    pub fn order(self) -> (Reverse<usize>, Reverse<EpochMillis>) {
        (Reverse(self.forks), Reverse(self.updated_at))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listing {
    tree: TreeId,
    owner: AccountId,
    cover: Cover,
    ranking: Ranking,
    source: Option<TreeId>,
    reach: Visibility,
}

impl Listing {
    pub fn new(
        tree: TreeId,
        owner: AccountId,
        cover: Cover,
        ranking: Ranking,
        source: Option<TreeId>,
        reach: Visibility,
    ) -> Listing {
        Listing {
            tree,
            owner,
            cover,
            ranking,
            source,
            reach,
        }
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn owner(&self) -> &AccountId {
        &self.owner
    }

    pub fn cover(&self) -> &Cover {
        &self.cover
    }

    pub fn ranking(&self) -> Ranking {
        self.ranking
    }

    pub fn source(&self) -> Option<TreeId> {
        self.source
    }

    pub fn reach(&self) -> Visibility {
        self.reach
    }

    pub fn rank(&self) -> ((Reverse<usize>, Reverse<EpochMillis>), TreeId) {
        (self.ranking.order(), self.tree)
    }
}

// A fork as the store keeps it: the copy, the roadmap it was forked from, and the account that forked it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fork {
    fork: TreeId,
    source: TreeId,
    owner: AccountId,
}

impl Fork {
    pub fn new(fork: TreeId, source: TreeId, owner: AccountId) -> Fork {
        Fork {
            fork,
            source,
            owner,
        }
    }

    pub fn fork(&self) -> TreeId {
        self.fork
    }

    pub fn source(&self) -> TreeId {
        self.source
    }

    pub fn owner(&self) -> &AccountId {
        &self.owner
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ForkChange {
    Came(Fork),
    Went { fork: TreeId },
}

impl ForkChange {
    pub fn came(owner: &AccountId, fork: TreeId, meta: &Touched<Meta>) -> Option<ForkChange> {
        if meta.before().is_some() {
            return None;
        }

        let source = meta.after()?.forked_from()?;

        Some(ForkChange::Came(Fork::new(fork, source, owner.clone())))
    }

    pub fn went(tree: &Touched<Tree>) -> Option<ForkChange> {
        match tree.life_change() {
            LifeChange::Went(tree) => Some(ForkChange::Went { fork: tree.id() }),
            LifeChange::Came(_) | LifeChange::Stayed { .. } | LifeChange::Absent => None,
        }
    }
}

pub struct Asker {
    reader: Reader,
    forked: BTreeSet<TreeId>,
}

impl Asker {
    pub fn new(reader: Reader, forked: BTreeSet<TreeId>) -> Asker {
        Asker { reader, forked }
    }

    pub fn reader(&self) -> &Reader {
        &self.reader
    }

    pub fn owns(&self, listing: &Listing) -> bool {
        self.reader.owns(listing.owner())
    }

    pub fn forked(&self, listing: &Listing) -> bool {
        self.forked.contains(&listing.tree())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GalleryEntry<'a> {
    listing: &'a Listing,
    mine: bool,
    forked: bool,
    source_title: Option<&'a str>,
}

impl<'a> GalleryEntry<'a> {
    pub fn new(
        listing: &'a Listing,
        mine: bool,
        forked: bool,
        source_title: Option<&'a str>,
    ) -> GalleryEntry<'a> {
        GalleryEntry {
            listing,
            mine,
            forked,
            source_title,
        }
    }

    pub fn listing(self) -> &'a Listing {
        self.listing
    }

    pub fn mine(self) -> bool {
        self.mine
    }

    pub fn forked(self) -> bool {
        self.forked
    }

    pub fn source_title(self) -> Option<&'a str> {
        self.source_title
    }
}

// Where a page ended in rank order, which the next page seeks past: its last listing's forks, update and tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RankCursor {
    ranking: Ranking,
    tree: TreeId,
}

impl RankCursor {
    pub const SEPARATOR: char = '.';

    pub fn new(text: &str) -> Result<RankCursor, AskError> {
        let refused = || AskError::Cursor {
            got: text.to_owned(),
        };
        let parts: Vec<&str> = text.split(RankCursor::SEPARATOR).collect();
        let [forks, updated_at, tree] = parts.as_slice() else {
            return Err(refused());
        };

        // A page's rank comes from signed 64-bit columns, so a number past them names no page and is refused.
        let forks: i64 = forks.parse().map_err(|_| refused())?;
        let updated_at: i64 = updated_at.parse().map_err(|_| refused())?;
        let forks = usize::try_from(forks).map_err(|_| refused())?;
        let updated_at = u64::try_from(updated_at).map_err(|_| refused())?;
        let tree = TreeId::new(tree).map_err(|_| refused())?;

        Ok(RankCursor {
            ranking: Ranking::new(forks, EpochMillis::new(updated_at)),
            tree,
        })
    }

    pub fn ranking(self) -> Ranking {
        self.ranking
    }

    pub fn tree(self) -> TreeId {
        self.tree
    }

    pub fn text(self) -> String {
        let forks = self.ranking.forks();
        let updated_at = self.ranking.updated_at().millis();
        let separator = RankCursor::SEPARATOR;

        format!(
            "{forks}{separator}{updated_at}{separator}{}",
            self.tree.text()
        )
    }
}

impl From<&Listing> for RankCursor {
    fn from(listing: &Listing) -> Self {
        RankCursor {
            ranking: listing.ranking(),
            tree: listing.tree(),
        }
    }
}

// What a gallery page asks: how many listings, past the rank its cursor carries; an empty value asks nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GalleryAsk {
    limit: PageLimit,
    cursor: Option<RankCursor>,
}

impl GalleryAsk {
    pub const MOST: usize = 60;

    pub fn new(limit: Option<&str>, cursor: Option<&str>) -> Result<GalleryAsk, AskError> {
        let limit = PageLimit::new(limit, GalleryAsk::MOST, GalleryAsk::MOST)?;
        let cursor = match cursor.filter(|asked| !asked.is_empty()) {
            None => None,
            Some(asked) => Some(RankCursor::new(asked)?),
        };

        Ok(GalleryAsk { limit, cursor })
    }

    // The first page, as long as a page may be: what the gallery's own page shows.
    pub fn first_page() -> GalleryAsk {
        GalleryAsk {
            limit: PageLimit::unasked(GalleryAsk::MOST),
            cursor: None,
        }
    }

    pub fn limit(self) -> PageLimit {
        self.limit
    }

    pub fn cursor(self) -> Option<RankCursor> {
        self.cursor
    }

    // How many listings a page reads: one past its limit, so the page knows whether more remain.
    pub fn listed(self) -> usize {
        self.limit.count() + 1
    }
}

// One page of the public listings in rank order as its asker sees it, with the count of them all and its sources.
pub struct Gallery {
    page: Vec<Listing>,
    more: bool,
    count: usize,
    sources: BTreeMap<TreeId, Heading>,
    asker: Asker,
}

impl Gallery {
    // `listed` follows the cursor in rank order and holds one listing past the page where more remain.
    pub fn new(mut listed: Vec<Listing>, limit: PageLimit, count: usize, asker: Asker) -> Gallery {
        let more = listed.len() > limit.count();
        listed.truncate(limit.count());

        Gallery {
            page: listed,
            more,
            count,
            sources: BTreeMap::new(),
            asker,
        }
    }

    // The roadmaps the page's forks were copied from, whose titles it may name.
    pub fn forked_from(&self) -> BTreeSet<TreeId> {
        self.page.iter().filter_map(Listing::source).collect()
    }

    pub fn with_sources(self, sources: Vec<Heading>) -> Gallery {
        Gallery {
            sources: sources.into_iter().map(|source| (source.tree(), source)).collect(),
            ..self
        }
    }

    pub fn count(&self) -> usize {
        self.count
    }

    // The page's last rank, which the next page asks past, while more remain.
    pub fn next_cursor(&self) -> Option<RankCursor> {
        if !self.more {
            return None;
        }

        self.page.last().map(RankCursor::from)
    }

    pub fn entries(&self) -> Vec<GalleryEntry<'_>> {
        self.page
            .iter()
            .map(|listing| {
                let source_title = listing
                    .source()
                    .and_then(|source| self.sources.get(&source))
                    .and_then(|source| source.source_title(self.asker.reader()));
                GalleryEntry::new(
                    listing,
                    self.asker.owns(listing),
                    self.asker.forked(listing),
                    source_title,
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use crate::blocks::{Block, Blocks};
    use crate::ids::{FracKey, StepId};
    use crate::records::{Branch, Edge, MarkStatus, Parent, Step};
    use crate::roadmap::Roadmap;
    use crate::time::{RecordStamp, Stamp};

    use super::*;

    fn id(number: u64) -> TreeId {
        TreeId::new(&format!("t_{number:016x}")).unwrap()
    }

    fn step(id: &str, hue: Hue) -> Step {
        Step::new(StepId::new(id).unwrap(), RecordStamp::Unstamped)
            .with_ord(FracKey::new(id))
            .with_color(hue)
    }

    fn listing(tree: u64, owner: &str, ranking: Ranking, source: Option<u64>) -> Listing {
        Listing::new(
            id(tree),
            AccountId::new(owner),
            Cover::new("Big plan".to_owned(), Counts::new(0, 3), None),
            ranking,
            source.map(id),
            Visibility::Public,
        )
    }

    fn ranking(forks: usize, updated_at: u64) -> Ranking {
        Ranking::new(forks, EpochMillis::new(updated_at))
    }

    #[test]
    fn a_listing_dates_a_root_by_its_own_edits_its_owners_marks_and_its_completed_openings() {
        let root = id(1);
        let subtree = id(2);
        let source = id(9);
        let mark = |step: &str, status: MarkStatus, at: u64| {
            Mark::new(
                StepId::new(step).unwrap(),
                status,
                RecordStamp::Minted(Stamp::new(at, 0, "r_aaaaaaaaaaaa")),
            )
            .with_recorded_at(EpochMillis::new(at))
        };

        let meta = Meta::new("Big plan".to_owned())
            .with_visibility(Visibility::Public)
            .with_reach(Visibility::Public)
            .with_forked_from(Some(source));
        let steps = vec![
            step("Alpha", Hue::Sky),
            step("Bravo", Hue::Sky).with_branch(Some(Branch::new(subtree, RecordStamp::Unstamped))),
            step("Charlie", Hue::Olive),
            step("Delta", Hue::Gold).with_present(false),
        ];
        let edges = vec![Edge::new(
            StepId::new("Alpha").unwrap(),
            StepId::new("Bravo").unwrap(),
        )];
        let marks = vec![
            mark("Alpha", MarkStatus::Complete, 3000).with_device_at(EpochMillis::new(6000)),
            mark("Bravo", MarkStatus::Unmarked, 9000),
        ];
        let holder = Roadmap::new(root, Some(meta), steps, edges, vec![], marks, vec![]).unwrap();
        let branch = Roadmap::new(
            subtree,
            Some(Meta::new(String::new())),
            vec![step("Small task", Hue::Sky)],
            vec![],
            vec![],
            vec![mark("Small task", MarkStatus::Complete, 5000)],
            vec![],
        )
        .unwrap();
        let trees = vec![
            Tree::new(root, None),
            Tree::new(
                subtree,
                Some(Parent::new(root, StepId::new("Bravo").unwrap())),
            ),
        ];
        let account =
            Account::new(AccountId::new("John Doe"), trees, vec![holder, branch]).unwrap();

        let marked_last = Exhibit::new(
            &account,
            root,
            4,
            OwnScopeEditedAt::new(EpochMillis::new(2000)),
        );
        let edited_last = Exhibit::new(
            &account,
            root,
            4,
            OwnScopeEditedAt::new(EpochMillis::new(10000)),
        );

        let listed = |updated_at: u64| {
            let cover = Cover::new("Big plan".to_owned(), Counts::new(2, 3), Some(Hue::Sky));
            let listing = Listing::new(
                root,
                AccountId::new("John Doe"),
                cover,
                ranking(4, updated_at),
                Some(source),
                Visibility::Public,
            );
            Exhibit::Listed(listing)
        };
        assert_eq!([marked_last, edited_last], [listed(5000), listed(10000)]);
    }

    #[test]
    fn a_root_stays_off_the_gallery_for_the_reason_it_names() {
        let roadmap = |tree: TreeId, title: &str, visibility: Visibility, step_count: usize| {
            let meta =
                Meta::new(title.to_owned()).with_visibility(visibility).with_reach(visibility);
            let steps = ["Alpha", "Bravo", "Charlie"][..step_count]
                .iter()
                .map(|id| step(id, Hue::Sky))
                .collect();
            Roadmap::new(tree, Some(meta), steps, vec![], vec![], vec![], vec![]).unwrap()
        };

        let trees = vec![
            Tree::new(id(1), None),
            Tree::new(id(2), None),
            Tree::new(id(3), None),
            Tree::new(id(4), None),
            Tree::new(id(6), None).with_present(false),
            Tree::new(
                id(7),
                Some(Parent::new(id(1), StepId::new("Alpha").unwrap())),
            ),
            Tree::new(id(8), None),
        ];
        let roadmaps = vec![
            roadmap(id(1), "Big plan", Visibility::Public, 3),
            roadmap(id(2), "Secret plan", Visibility::Private, 3),
            roadmap(id(3), "Small plan", Visibility::Public, 2),
            roadmap(id(4), " \t", Visibility::Public, 3),
            roadmap(id(6), "Gone plan", Visibility::Public, 3),
            roadmap(id(7), "Sub plan", Visibility::Public, 3),
        ];
        let john = Account::new(AccountId::new("John Doe"), trees, roadmaps).unwrap();

        let house_plan = roadmap(id(5), "House plan", Visibility::Public, 3);
        let house = Account::new(
            AccountId::new(AccountId::HOUSE),
            vec![Tree::new(id(5), None)],
            vec![house_plan],
        )
        .unwrap();

        let edited_at = OwnScopeEditedAt::new(EpochMillis::new(1000));
        let exhibits: Vec<Result<(TreeId, Visibility), Unlisted>> = [
            (&john, 1),
            (&john, 2),
            (&john, 3),
            (&john, 4),
            (&house, 5),
            (&john, 6),
            (&john, 7),
            (&john, 8),
        ]
        .into_iter()
        .map(
            |(account, number)| match Exhibit::new(account, id(number), 0, edited_at) {
                Exhibit::Listed(listing) => Ok((listing.tree(), listing.reach())),
                Exhibit::Unlisted(reason) => Err(reason),
            },
        )
        .collect();

        assert_eq!(
            exhibits,
            [
                Ok((id(1), Visibility::Public)),
                Ok((id(2), Visibility::Private)),
                Err(Unlisted::FewSteps { total: 2 }),
                Err(Unlisted::BlankTitle),
                Err(Unlisted::HouseAccount),
                Err(Unlisted::DeadRoot),
                Err(Unlisted::Subtree),
                Err(Unlisted::Absent),
            ]
        );
    }

    #[test]
    fn listings_rank_by_forks_then_last_activity_then_id() {
        let mut listings = [
            listing(1, "John Doe", ranking(0, 3000), None),
            listing(2, "John Doe", ranking(5, 1000), None),
            listing(3, "John Doe", ranking(0, 3000), None),
            listing(4, "John Doe", ranking(5, 2000), None),
            listing(5, "John Doe", ranking(0, 4000), None),
        ];

        listings.sort_by_key(Listing::rank);

        let ranked: Vec<TreeId> = listings.iter().map(Listing::tree).collect();
        assert_eq!(ranked, [id(4), id(2), id(5), id(1), id(3)]);
    }

    #[test]
    fn a_fork_comes_with_its_meta_and_goes_with_its_tree_record() {
        let fork = id(2);
        let source = id(1);
        let forked = Meta::new("Fork of big plan".to_owned()).with_forked_from(Some(source));
        let alive = Tree::new(fork, None);
        let dead = alive.clone().with_present(false);

        let john = AccountId::new("John Doe");
        let came = [
            ForkChange::came(&john, fork, &Touched::new(None, Some(forked.clone()))),
            ForkChange::came(
                &john,
                fork,
                &Touched::new(Some(forked.clone()), Some(forked)),
            ),
            ForkChange::came(
                &john,
                fork,
                &Touched::new(None, Some(Meta::new("Big plan".to_owned()))),
            ),
        ];
        let went = [
            ForkChange::went(&Touched::new(Some(alive.clone()), Some(dead))),
            ForkChange::went(&Touched::new(None, Some(alive))),
        ];

        assert_eq!(
            came,
            [
                Some(ForkChange::Came(Fork::new(fork, source, john))),
                None,
                None
            ]
        );
        assert_eq!(went, [Some(ForkChange::Went { fork }), None]);
    }

    #[test]
    fn a_page_keeps_its_limit_adds_what_depends_on_the_asker_and_names_only_alive_public_titled_roots_he_may_read()
     {
        let listed = vec![
            listing(7, "Jane Roe", ranking(5, 3000), None),
            listing(5, "John Doe", ranking(1, 2000), Some(1)),
            listing(8, "John Doe", ranking(0, 1000), Some(4)),
            listing(9, "John Doe", ranking(0, 1000), Some(6)),
            listing(10, "John Doe", ranking(0, 1000), Some(3)),
            listing(11, "John Doe", ranking(0, 1000), Some(12)),
            listing(12, "John Doe", ranking(0, 1000), Some(14)),
            listing(13, "John Doe", ranking(0, 500), None),
        ];
        let seven = PageLimit::new(Some("7"), 60, 60).unwrap();
        let public = |title: &str| Meta::new(title.to_owned()).with_reach(Visibility::Public);
        let under_house_plan = Some(Parent::new(id(1), StepId::new("Alpha").unwrap()));
        let alpha = step("Alpha", Hue::Sky).with_label("Alpha".to_owned());
        let janes = || AccountId::new("Jane Roe");
        let sources = vec![
            Heading::new(janes(), Tree::new(id(1), None), public("House plan")),
            Heading::new(
                janes(),
                Tree::new(id(4), None),
                Meta::new("Secret plan".to_owned()),
            ),
            Heading::new(
                janes(),
                Tree::new(id(6), None).with_present(false),
                public("Gone plan"),
            ),
            Heading::new(
                janes(),
                Tree::new(id(3), under_house_plan),
                public("Sub plan"),
            )
            .with_holder(alpha),
            Heading::new(janes(), Tree::new(id(12), None), public("")),
            Heading::new(
                AccountId::new("Tim Low"),
                Tree::new(id(14), None),
                public("Hidden plan"),
            ),
        ];
        let johns_eyes = || {
            let john = AccountId::new("John Doe");
            let tims = Block::new(
                john.clone(),
                AccountId::new("Tim Low"),
                id(15),
                EpochMillis::new(1_000),
            );
            Asker::new(
                Reader::new(john, Blocks::new(vec![tims])),
                BTreeSet::from([id(7)]),
            )
        };
        let gallery = Gallery::new(listed, seven, 8, johns_eyes());
        let forked_from = gallery.forked_from();
        let gallery = gallery.with_sources(sources);
        let one = PageLimit::new(Some("1"), 60, 60).unwrap();
        let last_listing = vec![listing(13, "John Doe", ranking(0, 500), None)];
        let last_page = Gallery::new(last_listing, one, 7, johns_eyes());

        let entries: Vec<(TreeId, bool, bool, Option<&str>)> = gallery
            .entries()
            .into_iter()
            .map(|entry| {
                (
                    entry.listing().tree(),
                    entry.mine(),
                    entry.forked(),
                    entry.source_title(),
                )
            })
            .collect();

        assert_eq!(
            forked_from,
            BTreeSet::from([id(1), id(3), id(4), id(6), id(12), id(14)])
        );
        assert_eq!(gallery.count(), 8);
        assert_eq!(
            gallery.next_cursor().map(RankCursor::text),
            Some("0.1000.t_000000000000000c".to_owned())
        );
        assert_eq!(last_page.next_cursor(), None);
        assert_eq!(
            entries,
            [
                (id(7), false, true, None),
                (id(5), true, false, Some("House plan")),
                (id(8), true, false, None),
                (id(9), true, false, None),
                (id(10), true, false, None),
                (id(11), true, false, None),
                (id(12), true, false, None),
            ]
        );
    }

    #[test]
    fn a_gallery_asks_up_to_60_listings_its_own_page_all_of_them_and_past_a_cursor_that_carries_its_rank_back_whole()
     {
        let asked = GalleryAsk::new(Some("60"), Some("2.5000.t_000000000000000c")).unwrap();
        let largest = "9223372036854775807.9223372036854775807.t_000000000000000c";
        let at_the_columns_end = GalleryAsk::new(None, Some(largest)).unwrap();
        let refused = [
            GalleryAsk::new(Some("61"), None),
            GalleryAsk::new(None, Some("t_000000000000000c")),
            GalleryAsk::new(None, Some("2.5000")),
            GalleryAsk::new(None, Some("-2.5000.t_000000000000000c")),
            GalleryAsk::new(None, Some("2.5000.t_000000000000000c.9")),
            GalleryAsk::new(None, Some("9223372036854775808.5000.t_000000000000000c")),
            GalleryAsk::new(None, Some("2.9223372036854775808.t_000000000000000c")),
        ]
        .map(|ask| ask.map_err(|error| error.to_string()));

        let cursor = asked.cursor().unwrap();
        assert_eq!(asked.limit().count(), 60);
        assert_eq!(
            GalleryAsk::first_page(),
            GalleryAsk::new(Some("60"), None).unwrap()
        );
        assert_eq!(cursor.ranking(), ranking(2, 5000));
        assert_eq!(cursor.tree(), id(12));
        assert_eq!(cursor.text(), "2.5000.t_000000000000000c");
        assert_eq!(
            at_the_columns_end.cursor().map(RankCursor::text),
            Some(largest.to_owned())
        );
        assert_eq!(
            refused,
            [
                Err("limit must be a number between 1 and 60; got 61".to_owned()),
                Err("cursor must be a gallery page's nextCursor, sent back as it came; got t_000000000000000c".to_owned()),
                Err("cursor must be a gallery page's nextCursor, sent back as it came; got 2.5000".to_owned()),
                Err("cursor must be a gallery page's nextCursor, sent back as it came; got -2.5000.t_000000000000000c".to_owned()),
                Err("cursor must be a gallery page's nextCursor, sent back as it came; got 2.5000.t_000000000000000c.9".to_owned()),
                Err("cursor must be a gallery page's nextCursor, sent back as it came; got 9223372036854775808.5000.t_000000000000000c".to_owned()),
                Err("cursor must be a gallery page's nextCursor, sent back as it came; got 2.9223372036854775808.t_000000000000000c".to_owned()),
            ]
        );
    }
}
