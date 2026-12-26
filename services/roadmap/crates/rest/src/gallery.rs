use product_roadmap::gallery::{Gallery, GalleryEntry, RankCursor};
use serde::Serialize;

// One page of the public listings as the web's gallery reads it, the count of them all and the next page's cursor.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryOut {
    entries: Vec<GalleryEntryOut>,
    count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_cursor: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryEntryOut {
    id: String,
    title: String,
    total: usize,
    done: usize,
    updated_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    dominant_kind: Option<&'static str>,
    forks: usize,
    mine: bool,
    forked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_title: Option<String>,
}

impl From<Gallery> for GalleryOut {
    fn from(gallery: Gallery) -> Self {
        Self {
            entries: gallery.entries().into_iter().map(GalleryEntryOut::from).collect(),
            count: gallery.count(),
            next_cursor: gallery.next_cursor().map(RankCursor::text),
        }
    }
}

impl From<GalleryEntry<'_>> for GalleryEntryOut {
    fn from(entry: GalleryEntry<'_>) -> Self {
        let listing = entry.listing();
        let cover = listing.cover();

        Self {
            id: listing.tree().text(),
            title: cover.title().to_owned(),
            total: cover.counts().total(),
            done: cover.counts().done(),
            updated_at: listing.ranking().updated_at().millis(),
            dominant_kind: cover.dominant_kind().map(|hue| hue.name()),
            forks: listing.ranking().forks(),
            mine: entry.mine(),
            forked: entry.forked(),
            source_title: entry.source_title().map(str::to_owned),
        }
    }
}
