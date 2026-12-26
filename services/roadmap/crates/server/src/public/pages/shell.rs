use std::ops::Range;
use std::path::{Path, PathBuf};

use actions::errors::{GalleryFailure, ReadFailure};
use product_roadmap::addresses::AppOrigin;

use crate::errors::{
    ContentFault, MissingMarker, PageFault, StartError, UnmadePage, UnmarkedShell, UnreadShell,
};

// A page's template in the web root, and the two comments its content is spliced between.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellFile {
    Index,
    Gallery,
}

impl ShellFile {
    pub fn all() -> [ShellFile; 2] {
        [ShellFile::Index, ShellFile::Gallery]
    }

    pub fn name(self) -> &'static str {
        match self {
            ShellFile::Index => "index.html",
            ShellFile::Gallery => "gallery.html",
        }
    }

    pub fn start_marker(self) -> &'static str {
        match self {
            ShellFile::Index => "<!-- meta:unfurl:start -->",
            ShellFile::Gallery => "<!-- wall:cards:start -->",
        }
    }

    pub fn end_marker(self) -> &'static str {
        match self {
            ShellFile::Index => "<!-- meta:unfurl:end -->",
            ShellFile::Gallery => "<!-- wall:cards:end -->",
        }
    }

    // What stands between the markers once the read that fills them failed: the index's own meta is true, the empty wall is not.
    pub fn stand_in(self) -> Option<&'static str> {
        match self {
            ShellFile::Index => None,
            ShellFile::Gallery => Some(
                r#"
        <div class="empty">
          <h2>The wall didn't load</h2>
          <p>Something went wrong on our side. Try again in a minute.</p>
          <a class="btn btn--pri btn--lg" href="/gallery">Try again</a>
        </div>
      "#,
            ),
        }
    }
}

// A page's template cut once at its markers: what lies between them is the page's to replace, the markers kept.
pub struct Shell<'a> {
    text: &'a str,
    content: Range<usize>,
}

impl<'a> Shell<'a> {
    // Refused unless the start marker is there and the end marker follows it.
    pub fn new(file: ShellFile, text: &'a str) -> Result<Shell<'a>, UnmarkedShell> {
        let start_marker = file.start_marker();
        let Some(start) = text.find(start_marker) else {
            return Err(UnmarkedShell::new(file, MissingMarker::Start));
        };

        let content_start = start + start_marker.len();
        let Some(content_length) = text[content_start..].find(file.end_marker()) else {
            return Err(UnmarkedShell::new(file, MissingMarker::End));
        };

        Ok(Shell {
            text,
            content: content_start..content_start + content_length,
        })
    }

    pub fn spliced(&self, content: &str) -> String {
        let before = &self.text[..self.content.start];
        let after = &self.text[self.content.end..];

        format!("{before}{content}{after}")
    }
}

// A page's content as its route read it, named by its page: what goes between its shell's markers, nothing, or why not.
pub enum PageContent {
    Share(Result<Option<String>, ReadFailure>),
    Gallery(Result<Option<String>, GalleryFailure>),
}

impl PageContent {
    pub fn file(&self) -> ShellFile {
        match self {
            PageContent::Share(_) => ShellFile::Index,
            PageContent::Gallery(_) => ShellFile::Gallery,
        }
    }

    // What its read gave, its failure named by the page.
    pub fn read(self) -> Result<Option<String>, ContentFault> {
        match self {
            PageContent::Share(read) => read.map_err(ContentFault::Share),
            PageContent::Gallery(read) => read.map_err(ContentFault::Gallery),
        }
    }
}

// A page as the web root makes it of its content: its shell with the content spliced in, or what went out without it.
pub enum PageText {
    Made(String),
    Fallback { text: String, fault: PageFault },
}

// The deployed web, mounted read-only: a page reads its shell as it is asked, since the web deploys on its own.
pub struct WebRoot {
    path: PathBuf,
}

impl WebRoot {
    // The site's own picture, which every share page and gallery card shows.
    pub const CARD_PATH: &str = "/og-image.png";

    // Refused unless every shell is there, readable, and holds its markers in order.
    pub async fn new(path: &Path) -> Result<WebRoot, StartError> {
        let web_root = WebRoot {
            path: path.to_owned(),
        };
        for file in ShellFile::all() {
            let text = web_root.text(file).await?;
            Shell::new(file, &text)?;
        }

        Ok(web_root)
    }

    pub fn card_url(origin: &AppOrigin) -> String {
        format!("{}{}", origin.text(), WebRoot::CARD_PATH)
    }

    // The shell as the web root holds it now.
    pub async fn text(&self, file: ShellFile) -> Result<String, UnreadShell> {
        let path = self.path.join(file.name());
        let text = tokio::fs::read_to_string(&path).await;

        text.map_err(|error| UnreadShell::new(file, path, error))
    }

    // The page its content makes of its shell: spliced, as it is, with its stand-in, as read, or unmade; each fault names every cause.
    pub async fn page(&self, content: PageContent) -> Result<PageText, Box<UnmadePage>> {
        let file = content.file();
        let read = content.read();

        let text = match self.text(file).await {
            Ok(text) => text,
            Err(unread) => return Err(Box::new(UnmadePage::new(unread, read.err()))),
        };

        let shell = match Shell::new(file, &text) {
            Ok(shell) => shell,
            Err(unmarked) => {
                let fault = match read {
                    Ok(_) => PageFault::Unmarked(unmarked),
                    Err(failure) => PageFault::UnmarkedAndReadFailed {
                        missing: unmarked.missing(),
                        failure,
                    },
                };
                return Ok(PageText::Fallback { text, fault });
            }
        };

        let failure = match read {
            Ok(Some(markup)) => return Ok(PageText::Made(shell.spliced(&markup))),
            Ok(None) => return Ok(PageText::Made(text)),
            Err(failure) => failure,
        };

        let Some(stand_in) = file.stand_in() else {
            let fault = PageFault::ReadFailed {
                failure,
                stand_in: false,
            };
            return Ok(PageText::Fallback { text, fault });
        };
        let text = shell.spliced(stand_in);
        let fault = PageFault::ReadFailed {
            failure,
            stand_in: true,
        };
        Ok(PageText::Fallback { text, fault })
    }
}

// Where a value lands in a page, which decides what of it is escaped: text between tags, or a quoted attribute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HtmlContext {
    Text,
    Attribute,
}

impl HtmlContext {
    pub fn escaped(self, value: &str) -> String {
        let mut escaped = String::with_capacity(value.len());
        for character in value.chars() {
            match character {
                '&' => escaped.push_str("&amp;"),
                '<' => escaped.push_str("&lt;"),
                '>' => escaped.push_str("&gt;"),
                '"' => match self {
                    HtmlContext::Text => escaped.push('"'),
                    HtmlContext::Attribute => escaped.push_str("&quot;"),
                },
                '\'' => match self {
                    HtmlContext::Text => escaped.push('\''),
                    HtmlContext::Attribute => escaped.push_str("&#39;"),
                },
                other => escaped.push(other),
            }
        }

        escaped
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use sync_server::errors::{AdapterReport, FaultCause, StoreFault};

    use super::*;

    #[test]
    fn a_shell_keeps_its_markers_and_everything_around_them_and_replaces_what_lies_between() {
        let text = "<head><!-- meta:unfurl:start --><title>Windmill</title><!-- meta:unfurl:end --></head>\
                    <!-- meta:unfurl:end -->";
        let shell = Shell::new(ShellFile::Index, text).unwrap();

        assert_eq!(
            shell.spliced("<title>Big plan</title>"),
            "<head><!-- meta:unfurl:start --><title>Big plan</title><!-- meta:unfurl:end --></head>\
             <!-- meta:unfurl:end -->"
        );
    }

    #[test]
    fn a_shell_without_its_markers_in_order_is_refused_naming_the_file_and_the_marker_it_lacks() {
        let refusals = [
            (ShellFile::Index, "<head><title>Windmill</title></head>"),
            (
                ShellFile::Index,
                "<!-- meta:unfurl:end --><title>Windmill</title><!-- meta:unfurl:start -->",
            ),
            (
                ShellFile::Gallery,
                "<!-- meta:unfurl:start --><!-- meta:unfurl:end -->",
            ),
            (ShellFile::Gallery, "<!-- wall:cards:start -->"),
        ]
        .map(|(file, text)| Shell::new(file, text).err().unwrap().to_string());

        assert_eq!(
            refusals,
            [
                "the web root's index.html holds no <!-- meta:unfurl:start -->",
                "the web root's index.html holds no <!-- meta:unfurl:end --> after its <!-- meta:unfurl:start -->",
                "the web root's gallery.html holds no <!-- wall:cards:start -->",
                "the web root's gallery.html holds no <!-- wall:cards:end --> after its <!-- wall:cards:start -->",
            ]
        );
    }

    #[tokio::test]
    async fn a_web_root_is_refused_at_start_unless_each_shell_is_read_with_its_markers_in_order() {
        let root =
            std::env::temp_dir().join(format!("roadmap-web-root-start-{}", std::process::id()));
        let unmarked = root.join("unmarked");
        let unread = root.join("unread");
        let whole = root.join("whole");
        for web in [&unmarked, &unread, &whole] {
            fs::create_dir_all(web).unwrap();
        }

        let index = "<head><!-- meta:unfurl:start --><title>Windmill</title><!-- meta:unfurl:end --></head>";
        let gallery =
            "<main><!-- wall:cards:start --><p>No roadmaps yet.</p><!-- wall:cards:end --></main>";
        fs::write(
            unmarked.join("index.html"),
            index.replace("<!-- meta:unfurl:end -->", ""),
        )
        .unwrap();
        fs::write(unmarked.join("gallery.html"), gallery).unwrap();
        fs::write(unread.join("index.html"), index).unwrap();
        fs::write(whole.join("index.html"), index).unwrap();
        fs::write(whole.join("gallery.html"), gallery).unwrap();

        let started = [
            WebRoot::new(&unmarked).await,
            WebRoot::new(&unread).await,
            WebRoot::new(&whole).await,
        ]
        .map(|started| started.map(|_| ()).map_err(|error| error.to_string()));
        fs::remove_dir_all(&root).unwrap();

        assert_eq!(
            started,
            [
                Err("WINDMILL_WEB_ROOT holds no web the pages can be served from: the web root's index.html \
                     holds no <!-- meta:unfurl:end --> after its <!-- meta:unfurl:start -->"
                    .to_owned()),
                Err(format!(
                    "WINDMILL_WEB_ROOT holds no web the pages can be served from: the web root's gallery.html \
                     was not read from {}: No such file or directory (os error 2)",
                    unread.join("gallery.html").display()
                )),
                Ok(()),
            ]
        );
    }

    #[tokio::test]
    async fn a_page_goes_out_spliced_as_it_is_with_its_stand_in_or_as_read_naming_every_cause_and_is_unmade_only_unread()
     {
        let web =
            std::env::temp_dir().join(format!("roadmap-web-root-page-{}", std::process::id()));
        fs::create_dir_all(&web).unwrap();

        let index = "<head><!-- meta:unfurl:start --><title>Windmill</title><!-- meta:unfurl:end --></head>";
        let gallery =
            "<main><!-- wall:cards:start --><p>No roadmaps yet.</p><!-- wall:cards:end --></main>";
        fs::write(web.join("index.html"), index).unwrap();
        fs::write(web.join("gallery.html"), gallery).unwrap();
        let web_root = WebRoot::new(&web).await.unwrap();

        let meta = || PageContent::Share(Ok(Some("<title>Big plan</title>".to_owned())));
        let outage = || {
            StoreFault::Fault(FaultCause::Adapter(AdapterReport::new(
                "postgres",
                "Big outage",
            )))
        };
        let share_failed = || PageContent::Share(Err(ReadFailure::Store(outage())));
        let wall_failed = || PageContent::Gallery(Err(GalleryFailure::Store(outage())));
        let spliced = web_root.page(meta()).await;
        let as_it_is = web_root.page(PageContent::Share(Ok(None))).await;
        let share_unread = web_root.page(share_failed()).await;
        let wall_unread = web_root.page(wall_failed()).await;

        let unmarked_index = index.replace("<!-- meta:unfurl:end -->", "");
        let unmarked_gallery = gallery.replace("<!-- wall:cards:end -->", "");
        fs::write(web.join("index.html"), &unmarked_index).unwrap();
        fs::write(web.join("gallery.html"), &unmarked_gallery).unwrap();
        let marker_lost = web_root.page(meta()).await;
        let marker_lost_and_share_unread = web_root.page(share_failed()).await;
        let marker_lost_and_wall_unread = web_root.page(wall_failed()).await;

        fs::remove_file(web.join("gallery.html")).unwrap();
        let shell_unread = web_root.page(PageContent::Gallery(Ok(None))).await;
        let shell_and_wall_unread = web_root.page(wall_failed()).await;
        fs::remove_dir_all(&web).unwrap();

        let pages = [
            spliced,
            as_it_is,
            share_unread,
            wall_unread,
            marker_lost,
            marker_lost_and_share_unread,
            marker_lost_and_wall_unread,
            shell_unread,
            shell_and_wall_unread,
        ]
        .map(|page| match page {
            Ok(PageText::Made(text)) => Ok((text, None)),
            Ok(PageText::Fallback { text, fault }) => Ok((text, Some(fault.to_string()))),
            Err(unmade) => Err(unmade.to_string()),
        });
        let unread_gallery = format!(
            "the web root's gallery.html was not read from {}: No such file or directory (os error 2)",
            web.join("gallery.html").display()
        );
        assert_eq!(
            pages,
            [
                Ok((
                    "<head><!-- meta:unfurl:start --><title>Big plan</title><!-- meta:unfurl:end --></head>"
                        .to_owned(),
                    None
                )),
                Ok((index.to_owned(), None)),
                Ok((
                    index.to_owned(),
                    Some(
                        "the shared roadmap was not read: fault: postgres: Big outage, so index.html went out as read"
                            .to_owned()
                    )
                )),
                Ok((
                    r#"<main><!-- wall:cards:start -->
        <div class="empty">
          <h2>The wall didn't load</h2>
          <p>Something went wrong on our side. Try again in a minute.</p>
          <a class="btn btn--pri btn--lg" href="/gallery">Try again</a>
        </div>
      <!-- wall:cards:end --></main>"#
                        .to_owned(),
                    Some(
                        "the gallery was not read: fault: postgres: Big outage, so gallery.html went out saying \
                         it didn't load"
                            .to_owned()
                    )
                )),
                Ok((
                    unmarked_index.clone(),
                    Some(
                        "the web root's index.html holds no <!-- meta:unfurl:end --> after its \
                         <!-- meta:unfurl:start -->, so it went out as read"
                            .to_owned()
                    )
                )),
                Ok((
                    unmarked_index,
                    Some(
                        "the web root's index.html holds no <!-- meta:unfurl:end --> after its \
                         <!-- meta:unfurl:start -->, and the shared roadmap was not read: fault: postgres: \
                         Big outage, so it went out as read"
                            .to_owned()
                    )
                )),
                Ok((
                    unmarked_gallery,
                    Some(
                        "the web root's gallery.html holds no <!-- wall:cards:end --> after its \
                         <!-- wall:cards:start -->, and the gallery was not read: fault: postgres: Big outage, \
                         so it went out as read"
                            .to_owned()
                    )
                )),
                Err(unread_gallery.clone()),
                Err(format!(
                    "{unread_gallery}, and the gallery was not read: fault: postgres: Big outage"
                )),
            ]
        );
    }

    #[test]
    fn text_escapes_what_opens_markup_and_an_attribute_the_quotes_that_would_close_it_too() {
        let value = "Rock & roll <b>\"loud\"</b> it's";

        let escaped =
            [HtmlContext::Text, HtmlContext::Attribute].map(|context| context.escaped(value));

        assert_eq!(
            escaped,
            [
                "Rock &amp; roll &lt;b&gt;\"loud\"&lt;/b&gt; it's",
                "Rock &amp; roll &lt;b&gt;&quot;loud&quot;&lt;/b&gt; it&#39;s",
            ]
        );
    }
}
